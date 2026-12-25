//! Boxed values (docs/internals/design/semantics.md "Which types are counted"): an array or object
//! type that the program shares is stored as a counted box — the value is a `Ptr` to the
//! inline value it used to be, with the count in front. A pointer to the inline value is what
//! borrows pass anyway, so only creating, dropping and deep-copying boxed values differs; every
//! access to the contents goes through [`FnLower::content`].

use velt_sema::hir::TyId;

use super::array_view::ViewSync;
use super::glue::Glue;
use super::operand::proj;
use super::FnLower;
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The inline value of the value at `place` of concrete type `t`: the place itself, or for
    /// a boxed type what its pointer points to (retained while a stabilized borrow is lowered).
    pub(super) fn content(&mut self, place: &Place, t: TyId) -> Place {
        self.content_with(place, t, ViewSync::All)
    }

    /// [`Self::content`], where a view (array_view.rs) needs only `sync` of its mirror.
    pub(super) fn content_with(&mut self, place: &Place, t: TyId, sync: ViewSync) -> Place {
        if !self.cx.boxed(t) {
            return place.clone();
        }
        let payload = self.cx.payload_ty(t);
        let base = self.retained_hop(place, t);
        let hdr = proj(&base, Proj::Deref(payload));
        if self.cx.tuple_view(t) {
            return self.tuple_view_inline(hdr, t, &sync);
        }
        match self.cx.array_view(t) {
            true => self.view_inline(hdr, t, sync),
            false => hdr,
        }
    }

    /// The value of type `t` made from the inline value `v` (owned): for a boxed type, a new
    /// box (count 1) holding it. The result is not registered for dropping.
    pub(super) fn box_value(&mut self, v: Operand, t: TyId) -> Operand {
        if !self.cx.boxed(t) || self.dead() {
            return v;
        }
        let payload = self.cx.payload_ty(t);
        let p = self.counted_alloc_of(payload, t);
        let pp = self.operand_place(p.clone(), Ty::Ptr);
        self.assign(proj(&pp, Proj::Deref(payload)), Rvalue::Use(v));
        p
    }

    /// Drop of a boxed value at `place`: release one reference; the last one drops the inline
    /// value with `inner` and frees the box.
    pub(super) fn drop_boxed(
        &mut self,
        place: &Place,
        t: TyId,
        inner: impl FnOnce(&mut Self, &Place),
    ) {
        let payload = self.cx.payload_ty(t);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        let pp = self.operand_place(p.clone(), Ty::Ptr);
        let value = proj(&pp, Proj::Deref(payload));
        let q = p.clone();
        let weak = self.cx.weak_capable(t);
        self.release_of(p, t, weak, |lw| {
            inner(lw, &value);
            lw.box_free(q, payload, t);
        });
        self.goto(done);
        self.switch_to(done);
    }

    /// [`Self::drop_boxed`] of a type the cycle collector tracks: its last release is a call, so that the
    /// others, a count and two tests, are inlined where a value is released (bench: a loop that reads
    /// arrays of a shared object).
    pub(super) fn drop_tracked_box(&mut self, place: &Place, t: TyId) {
        self.release_box(place, t, |lw, p| lw.drop_box_apart(p, t));
    }

    /// Releases the box at `place` of type `t`: `last` has the last reference to it.
    pub(super) fn release_box(
        &mut self,
        place: &Place,
        t: TyId,
        last: impl FnOnce(&mut Self, Operand),
    ) {
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        let (q, weak) = (p.clone(), self.cx.weak_capable(t));
        self.release_of(p, t, weak, |lw| last(lw, q));
        self.goto(done);
        self.switch_to(done);
    }

    /// The value of the box `p` of the tracked type `t` dropped and the box freed, by the glue a
    /// collection does the same with.
    pub(super) fn drop_box_apart(&mut self, p: Operand, t: TyId) {
        for g in [Glue::CycleFields, Glue::CycleFree] {
            let w = self.cast_to(p.clone(), Ty::Ptr, Ty::U64);
            self.call_glue(g, t, vec![w]);
        }
    }

    /// Frees the box `p` of type `t`, its value dropped: out of its owner's tracked set first, when it
    /// joined one.
    pub(super) fn box_free(&mut self, p: Operand, payload: Ty, t: TyId) {
        if self.cx.tracked_class(t) {
            self.untrack(p.clone(), false);
        }
        self.counted_free(p, payload);
    }

    /// Deep copy of a boxed value at `src` into `dst`: a new box whose inline value is copied
    /// by `inner(src value, dst value)`.
    pub(super) fn clone_boxed(
        &mut self,
        src: &Place,
        dst: &Place,
        t: TyId,
        inner: impl FnOnce(&mut Self, &Place, &Place),
    ) {
        let payload = self.cx.payload_ty(t);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(src.clone())));
        self.assign(dst.clone(), Rvalue::Use(p.clone()));
        let done = self.new_block();
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        // During a transfer, a box referenced more than once is copied once.
        let found = self.cx.copied_across(t).then(|| {
            self.find_copy(p.clone(), t, |lw, copy| {
                lw.assign(dst.clone(), Rvalue::Use(copy));
                lw.goto(done);
            })
        });
        let new = self.counted_alloc_of(payload, t);
        if let Some(found) = found {
            self.record_copy(found, p.clone(), new.clone());
        }
        let sp = self.operand_place(p, Ty::Ptr);
        let np = self.operand_place(new.clone(), Ty::Ptr);
        inner(
            self,
            &proj(&sp, Proj::Deref(payload)),
            &proj(&np, Proj::Deref(payload)),
        );
        self.assign(dst.clone(), Rvalue::Use(new));
        self.goto(done);
        self.switch_to(done);
    }
}
