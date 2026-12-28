//! The numbers inside an array, a tuple or a record a write or an argument passes through `any`
//! (#5849): after `o.xs = [2.5]` on an `i32[]` field, a read of `o.xs[0]` stops with the
//! `TypeError` of `o.n = 2.5` (any_number.rs). An `any` holding an array of another element type
//! becomes a view of it, whose elements convert when a read reaches them (array_view.rs,
//! tuple_view.rs, record_view.rs), and a cast's view (`x as i32[]`) truncates, as `x as i32` does.
//! So the program read `2` where Node has `2.5`.
//!
//! The view such a write makes notes that it keeps its numbers (`kept` of std's `ArrayView`,
//! `TupleView` and `RecordViewSource`), and each element it converts from then on is kept or stops
//! ([`Numeric::Exact`](super::any_number::Numeric)). The note costs the write the same whatever
//! the length: no element is read by the write (a getter among them runs when its value is read,
//! as in Node), and one no read reaches stops nothing. A nested array or record gets its own note
//! when the view converts it.
//!
//! An array has one live view per type, so a cast's view and a write's are one value: the note
//! stays once made, and a read through the cast then stops where it truncated before. A value of
//! the target's own type (an `i32[]`) is no view, and holds only integers.
//!
//! An object of another object type is built from the members of the one passed
//! (any_object_fill.rs): the write reads them, so a member's number that doesn't fit stops the
//! write itself, as `o.n = 2.5` does (`keeps_members`, and the glue `AnyUnboxKept`, whose slow
//! path builds the object). Where the conversion makes a view of the object instead
//! (any_view.rs), the view is noted (`#kept` of std's `Proxy`) and its reads stop.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, TyId, TyKind};

use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{unit, FnLower};
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The field `kept` of std's `TupleView` and `RecordViewSource`.
const TUPLE_KEPT: u32 = 1;
const RECORD_KEPT: u32 = 3;

impl super::Cx<'_> {
    /// The object types whose objects are not copied to `ty` where it is read as a part
    /// (`ObjectViews::unkept`).
    pub(super) fn unkept_sources(&mut self, ty: TyId) -> Vec<TyId> {
        super::record::answer("unkept_sources", ty, |o| {
            let all = self.hir.object_views().unkept().all(o);
            self.sources_to(all, ty)
        })
    }

    /// The object types whose objects no conversion the program writes copies to `ty`
    /// (`ObjectViews::uncopied_casts`).
    pub(super) fn uncopied_sources(&mut self, ty: TyId) -> Vec<TyId> {
        super::record::answer("uncopied_sources", ty, |o| {
            let all = self.hir.object_views().uncopied_casts().all(o);
            self.sources_to(all, ty)
        })
    }

    fn sources_to(&mut self, all: &[(TyId, TyId)], ty: TyId) -> Vec<TyId> {
        if all.is_empty() {
            return vec![];
        }
        let ty = self.canon(ty);
        (all.iter())
            .map(|&(s, t)| (self.canon(s), self.canon(t)))
            .filter(|&(s, t)| t == ty && s != t)
            .map(|pair| pair.0)
            .collect()
    }
}

impl FnLower<'_, '_> {
    /// `any_unbox` of the value a write or an argument passes for a `t` (the `any` at `p`, owned,
    /// consumed here): its numbers are kept, or stop with the `TypeError`.
    pub(super) fn any_unbox_written(&mut self, p: &Place, t: TyId) -> Operand {
        let any = self.cx.any_ty();
        self.any_unbox_noted(t, |lw| lw.any_unbox(p, any, t))
    }

    /// `unbox`, a conversion to `t`, as a write's.
    fn any_unbox_noted(&mut self, t: TyId, unbox: impl FnOnce(&mut Self) -> Operand) -> Operand {
        let write = self.integer_number(t);
        let outer = std::mem::replace(&mut self.any_write, write);
        let members = std::mem::replace(&mut self.keeps_members, true);
        let v = unbox(self);
        self.keeps_members = members;
        self.any_write = outer;
        self.numbers_kept(v, t)
    }

    /// [`Self::any_unbox_written`] where the conversion may make a view of an object (any_view.rs
    /// `any_unbox_view`).
    pub(super) fn any_unbox_view_kept(&mut self, p: &Place, t: TyId) -> Operand {
        let any = self.cx.any_ty();
        self.any_unbox_noted(t, |lw| lw.any_unbox_view(p, any, t))
    }

    /// The member at `p` of an object being built from another's, as its type `t`: kept where the
    /// object is a write's.
    pub(super) fn any_unbox_member(&mut self, p: &Place, t: TyId) -> Operand {
        let any = self.cx.any_ty();
        match self.keeps_members {
            true => self.any_unbox_written(p, t),
            false => self.any_unbox(p, any, t),
        }
    }

    /// The element at `p` a view converts to its type `t`: [`Self::any_unbox_view_kept`] where
    /// `kept` says so (asked only for a type that may hold an integer), else a cast's
    /// `any_unbox_view`.
    pub(super) fn any_unbox_kept_if(
        &mut self,
        p: &Place,
        t: TyId,
        kept: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let any = self.cx.any_ty();
        self.part_unkept(p, t);
        // Its elements are parts too: the view of the array notes it.
        if self.items_unkept(t, &mut vec![]) {
            return self.any_unbox_view_kept(p, t);
        }
        if !self.holds_integers(t) {
            return self.any_unbox_view(p, any, t);
        }
        let kept = kept(self);
        let vt = self.cx.ty(t);
        let out = Place::local(self.temp(vt));
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(kept, yes, no);
        self.switch_to(yes);
        let v = self.any_unbox_view_kept(p, t);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
        let v = self.any_unbox_view(p, any, t);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The `TypeError` where the part of an object, a record or an array at `p` (owned), read as its
    /// field's or its elements' type `t`, is an object whose copy the program could tell from it
    /// (`ObjectViews::unkept`). A cast the program writes makes the copy it always made: only a part
    /// is read again. An array's elements are parts where the array is one: its view is noted as one
    /// that keeps its numbers.
    pub(super) fn part_unkept(&mut self, p: &Place, t: TyId) {
        let mut sources = vec![];
        for m in self.part_members(t) {
            sources.extend(self.cx.unkept_sources(m));
            sources.extend(self.cx.uncopied_sources(m));
        }
        self.stop_copies(p, t, sources);
    }

    /// As [`Self::part_unkept`] of the value the program itself converts
    /// (`ObjectViews::uncopied_casts`).
    pub(super) fn cast_uncopied(&mut self, p: &Place, t: TyId) {
        let mut sources = vec![];
        for m in self.part_members(t) {
            sources.extend(self.cx.uncopied_sources(m));
        }
        self.stop_copies(p, t, sources);
    }

    /// The `TypeError` where the `any` at `p` holds an object of one of the types `sources`, of which
    /// the conversion to `t` would make a copy.
    fn stop_copies(&mut self, p: &Place, t: TyId, mut sources: Vec<TyId>) {
        if sources.is_empty() || self.cx.boxing.proxies_anywhere.get() {
            return;
        }
        // (Another member of a union may take it.)
        for m in self.part_members(t) {
            let taken = self.view_sources(m);
            sources.retain(|s| *s != m && !taken.contains(s));
        }
        sources.sort_unstable();
        sources.dedup();
        let Some(imp) = self.cx.hir.any_impl() else {
            return;
        };
        for s in sources {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let own = self.vtable_addr(super::glue::VtableKey::Impl(imp, s));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, own));
            let (stop, next) = (self.new_block(), self.new_block());
            self.branch(is, stop, next);
            self.switch_to(stop);
            let any = self.cx.any_ty();
            self.any_type_error_owning(p, any, t);
            self.switch_to(next);
        }
    }

    /// Is `t` an array, one or-null, or a union with such a member, of elements that
    /// [`Self::part_unkept`] may stop? `seen`: the arrays on the way, one of which may hold itself
    /// (`type Tree = string | Tree[]`).
    fn items_unkept(&mut self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        self.part_members(t).into_iter().any(|m| {
            let TyKind::Array(e) = self.cx.kind(m) else {
                return false;
            };
            if seen.contains(&m) {
                return false;
            }
            seen.push(m);
            (self.part_members(e).into_iter())
                .any(|m| {
                    !self.cx.unkept_sources(m).is_empty()
                        || !self.cx.uncopied_sources(m).is_empty()
                        || self.items_unkept(m, seen)
                })
        })
    }

    /// What a value of type `t` may be: `t` out of its options, or the members of that union.
    fn part_members(&mut self, t: TyId) -> Vec<TyId> {
        let mut core = t;
        while let TyKind::Option(inner, _) = self.cx.kind(core) {
            core = inner;
        }
        match self.cx.kind(core) {
            TyKind::Adt(d, _) if self.cx.is_union(core) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (0..n).flat_map(|v| self.cx.variant_tys(core, v)).collect()
            }
            _ => vec![core],
        }
    }

    /// The `t` at `v`, converted from an `any` of type `from`, where it is an argument's
    /// (any_number.rs `any_to_kept`): [`Self::numbers_kept`].
    pub(super) fn argument_kept(&mut self, v: Operand, from: TyId, t: TyId) -> Operand {
        match self.any_exact_args && from == self.cx.any_ty() {
            true => self.numbers_kept(v, t),
            false => v,
        }
    }

    /// The value `v` of type `t`, the views in it noted to keep their numbers (module docs).
    fn numbers_kept(&mut self, v: Operand, t: TyId) -> Operand {
        if self.dead() || !self.holds_container(t) {
            return v;
        }
        let vt = self.cx.ty(t);
        let p = Place::local(self.copy_to_temp(v, vt));
        // An array or a record on the spot: a few tests, where a call needs the value in memory.
        match self.cx.kind(t) {
            TyKind::Array(_) => self.keep_numbers(&p, t),
            TyKind::Adt(..) if !self.cx.is_union(t) => self.keep_numbers(&p, t),
            _ => self.numbers_kept_call(&p, t),
        }
        Operand::Copy(p)
    }

    fn numbers_kept_call(&mut self, p: &Place, t: TyId) {
        let f = self.cx.late_glue(Glue::AnyNumbersKept, t);
        let at = self.addr(p.clone());
        self.call(Callee::Func(f), vec![at], None, false);
    }

    /// `Glue::AnyNumbersKept` of `t`, for the value at `v`.
    pub(super) fn numbers_kept_body(&mut self, v: vir::Local, t: TyId) {
        let p = self.deref_param(v, t);
        self.keep_numbers(&p, t);
        self.terminate(Terminator::Return(unit()));
    }

    fn keep_numbers(&mut self, p: &Place, t: TyId) {
        if !self.holds_container(t) {
            return;
        }
        match self.cx.kind(t) {
            TyKind::Option(x, _) => {
                let some = self.option_is_some(p, t);
                let done = self.new_block();
                self.when(some, done);
                let payload = self.some_payload(p, t);
                self.keep_numbers(&payload, x);
                self.goto(done);
                self.switch_to(done);
            }
            _ if self.cx.is_union(t) => self.for_each_variant_total(p, t, |lw, _, parts| {
                for (part, pt) in parts {
                    lw.keep_numbers(&part, pt);
                }
            }),
            TyKind::Array(e) if self.cx.array_view(t) => {
                let payload = self.cx.payload_ty(t);
                let (is, view) = self.array_view_of_hdr(&proj(p, Proj::Deref(payload)));
                let (first, done) = (self.new_block(), self.new_block());
                self.when(is, done);
                let kept = self.view_field(&view, e, "kept");
                self.branch(Operand::Copy(kept), done, first);
                self.switch_to(first);
                hooks::array_view_kept(self, [e], ty::ArrayView::arg(view)).emit(self);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Tuple(_) if self.cx.tuple_view(t) => self.keep_tuple(p, t),
            _ if self.cx.record_view(t) => self.when_view(p, t, |lw, src, _| {
                if let Some(kept) = lw.record_view_kept(src) {
                    lw.assign(kept, Rvalue::Use(Self::ctrue()));
                }
            }),
            _ if self.object_viewed(t) => self.keep_object_view(p),
            _ => {}
        }
    }

    /// [`Self::keep_numbers`] of the tuple of the view type `t` at `p`. Its elements are converted
    /// already, so the views among them get their notes here, once (a tuple may hold itself); a
    /// number is converted again by each read.
    fn keep_tuple(&mut self, p: &Place, t: TyId) {
        let payload = self.cx.payload_ty(t);
        let hdr = proj(p, Proj::Deref(payload));
        let (is, view) = self.tuple_view_word(&hdr);
        let (first, done) = (self.new_block(), self.new_block());
        self.when(is, done);
        let kept = self.tuple_view_kept(&view);
        self.branch(Operand::Copy(kept.clone()), done, first);
        self.switch_to(first);
        self.assign(kept, Rvalue::Use(Self::ctrue()));
        for (i, e) in self.tuple_elems(t).into_iter().enumerate() {
            if self.holds_container(e) {
                let at = proj(&hdr, Proj::Field(self.cx.vir_field(t, i as u32)));
                let next = self.new_block();
                let read = self.part_read(&view, i);
                self.when(read, next);
                self.numbers_kept_call(&at, e);
                self.goto(next);
                self.switch_to(next);
            }
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// Whether the tuple view of the view object `v` (untagged) keeps its numbers.
    pub(super) fn tuple_view_kept(&mut self, v: &Operand) -> Place {
        let class = self.tuple_view_class();
        self.proxy_hot_place(v, class, TUPLE_KEPT)
    }

    /// Whether the record view whose source is `src` keeps its numbers.
    pub(super) fn record_view_kept(&mut self, src: Operand) -> Option<Place> {
        let class = self.cx.view_source_ty()?;
        let src = self.record_place(src);
        Some(self.field_place(&src, class, RECORD_KEPT))
    }

    /// Does the conversion of an `any` to `t` build an object with an integer in it (one or-null,
    /// or a union's member, too)?
    pub(super) fn builds_integers(&mut self, t: TyId) -> bool {
        if let TyKind::Option(x, _) = self.cx.kind(t) {
            return self.builds_integers(x);
        }
        if let TyKind::Adt(d, _) = self.cx.kind(t) {
            if self.cx.is_union(t) {
                let n = self.cx.enum_def(d).variants.len() as u32;
                let members: Vec<TyId> = (0..n).flat_map(|k| self.cx.variant_tys(t, k)).collect();
                return members.into_iter().any(|m| self.builds_integers(m));
            }
        }
        let mut seen = FxHashSet::from_iter([t]);
        let fields = self.object_fields(t);
        fields.into_iter().any(|f| self.integers_in(f, &mut seen))
    }

    /// The types of the fields of the object type `t`, which a conversion may build from another
    /// object's members; none for any other type.
    fn object_fields(&mut self, t: TyId) -> Vec<TyId> {
        if self.cx.mentions_ph(t) || self.prelude_record(t).is_some() {
            return vec![];
        }
        let Some((d, _)) = self.plain_adt(t) else {
            return vec![];
        };
        match self.cx.adt_def(d).kind {
            hir::AdtKind::Anon | hir::AdtKind::Struct => self.cx.adt_field_tys(t),
            _ => vec![],
        }
    }

    /// May a value of type `t` be or hold an integer: is `t` an integer type, or one with an
    /// integer type inside an array, a tuple, a record or an object (or-null, or a union with such
    /// a member)?
    pub(super) fn holds_integers(&mut self, t: TyId) -> bool {
        self.integers_in(t, &mut FxHashSet::default())
    }

    /// Is `t` an array, a tuple or a record with an integer inside, or an object that a view may
    /// stand for, one or-null, or a union with such a member?
    fn holds_container(&mut self, t: TyId) -> bool {
        self.container_in(t, false, &mut FxHashSet::default())
    }

    fn integers_in(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        // (An object no copy is made of stops where a number does: `part_unkept`.)
        self.integer_number(t)
            || !self.cx.unkept_sources(t).is_empty()
            || (seen.insert(t) && self.container_in(t, true, seen))
    }

    /// `objects`: an object counts as a container too, whether or not a view may stand for it.
    fn container_in(&mut self, t: TyId, objects: bool, seen: &mut FxHashSet<TyId>) -> bool {
        let items = match self.cx.kind(t) {
            TyKind::Option(x, _) => return self.container_in(x, objects, seen),
            TyKind::Adt(d, _) if self.cx.is_union(t) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                let members: Vec<TyId> = (0..n).flat_map(|k| self.cx.variant_tys(t, k)).collect();
                return members
                    .into_iter()
                    .any(|m| self.container_in(m, objects, seen));
            }
            TyKind::Array(e) => vec![e],
            TyKind::Tuple(es) => es,
            _ => match self.prelude_record(t) {
                Some((k, v)) if matches!(self.cx.kind(k), TyKind::Str) => vec![v],
                None if objects || self.object_viewed(t) => self.object_fields(t),
                _ => return false,
            },
        };
        items.into_iter().any(|e| self.integers_in(e, seen))
    }

    /// Is `e` a `bool`: the second argument of std's `anyToKept`, where another `AnyTo` has text?
    pub(super) fn is_bool(&self, e: &hir::Expr) -> bool {
        matches!(self.cx.kind(e.ty), TyKind::Bool)
    }
}
