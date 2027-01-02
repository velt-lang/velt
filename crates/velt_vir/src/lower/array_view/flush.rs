//! What a change through an array view (`array_view`) writes back to the original array.

use velt_sema::hir::TyId;

use super::super::hook_calls::{self as hooks, ty, HookTy};
use super::super::operand::proj;
use super::super::{cint, ice, FnLower};
use super::{ViewFlush, ViewPart};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// After a change through the array of the view type `t` whose box pointer is `bx`: a
    /// view writes its mirror back to the original, as much of it as `what` says changed.
    pub(in crate::lower) fn view_flush(&mut self, bx: Operand, t: TyId, what: ViewFlush) {
        if self.dead() {
            return;
        }
        if let ViewFlush::Past(past, what) = what {
            let join = self.new_block();
            self.when(Operand::Copy(Place::local(past)), join);
            self.view_flush(bx, t, *what);
            self.goto(join);
            return self.switch_to(join);
        }
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let pp = self.operand_place(bx, Ty::Ptr);
        let hdr = proj(&pp, Proj::Deref(payload));
        let (yes, join) = (self.new_block(), self.new_block());
        if matches!(what, ViewFlush::All) && self.view_called(ViewPart::Flush, t) {
            self.view_asked(&hdr, join);
            let own = self.addr(hdr);
            self.view_call(ViewPart::Flush, vec![own], t, None);
            self.goto(join);
            return self.switch_to(join);
        }
        self.unless_filled(&hdr, join);
        let (is, v) = self.array_view_of_hdr(&hdr);
        self.branch(is, yes, join);
        self.switch_to(yes);
        let view = || ty::ArrayView::arg(v.clone());
        let stored = matches!(what, ViewFlush::Stored(_));
        match what {
            ViewFlush::All => _ = hooks::array_view_flush(self, [e], view()).emit(self),
            ViewFlush::Kept => _ = hooks::array_view_flush_kept(self, [e], view()).emit(self),
            ViewFlush::From(i) => {
                let i = ty::USize::arg(i);
                _ = hooks::array_view_flush_from(self, [e], view(), i).emit(self);
            }
            ViewFlush::Past(..) => ice("a write told apart twice"),
            ViewFlush::Slots(at) | ViewFlush::Stored(at) => {
                for i in at {
                    let seen = self.view_field(&v, e, "seen");
                    let kept = self.extras_aside((&seen, t), &i, e);
                    let i = ty::USize::arg(i);
                    let stored = ty::Bool::arg(cint(i128::from(stored), Ty::Bool));
                    _ = hooks::array_view_flush_at(self, [e], view(), i, stored).emit(self);
                    self.extras_restore(kept);
                }
            }
        }
        self.goto(join);
        self.switch_to(join);
    }

    /// Before element `i` of the array at `seen` (of type `arr`, elements `e`), a view's mirror of
    /// another array, is written back into that one after a write into it: its extra keys are set
    /// aside, so that it goes back as the type's fields alone. With them it would replace the
    /// original's element, the object they are read in, by a copy of it. What
    /// [`Self::extras_restore`] takes: where they were, and the field's content.
    fn extras_aside(
        &mut self,
        (seen, arr): (&Place, TyId),
        i: &Operand,
        e: TyId,
    ) -> Option<(Place, Place)> {
        // In code shared by element types nothing writes into an element, only over it.
        if self.cx.is_ph(e) || self.cx.extras_slot(e).is_none() || self.cx.ty(e) != Ty::Ptr {
            return None;
        }
        // The address of the field, `null` for no such element.
        let at = Place::local(self.temp(Ty::Ptr));
        let held = Place::local(self.temp(Ty::Ptr));
        let null = || Rvalue::Use(cint(0, Ty::Ptr));
        self.assign(at.clone(), null());
        self.assign(held.clone(), null());
        let content = self.content(seen, arr);
        let len = Operand::Copy(proj(&content, Proj::Field(1)));
        let inside = Rvalue::Binary(BinOp::Lt, i.clone(), len);
        let inside = self.rvalue_temp(Ty::Bool, inside);
        let (there, done) = (self.new_block(), self.new_block());
        self.branch(inside, there, done);
        self.switch_to(there);
        let ep = self.elem_place(&content, i.clone(), e);
        let p = Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr));
        // An element that is a view of the original's (#5879): the write went to that object.
        if self.cx.proxiable(e) {
            let tagged = self.proxy_tagged(Operand::Copy(p.clone()));
            let own = self.new_block();
            self.branch(tagged, done, own);
            self.switch_to(own);
        }
        if let Some(slot) = self.extras_place(&p, e) {
            let a = self.addr(slot.clone());
            self.assign(at.clone(), Rvalue::Use(a));
            self.assign(held.clone(), Rvalue::Use(Operand::Copy(slot.clone())));
            self.assign(slot, null());
        }
        self.goto(done);
        self.switch_to(done);
        Some((at, held))
    }

    /// The extra keys [`Self::extras_aside`] set aside, back where they were.
    fn extras_restore(&mut self, kept: Option<(Place, Place)>) {
        let Some((at, held)) = kept.filter(|_| !self.dead()) else {
            return;
        };
        let some = Rvalue::Binary(BinOp::Ne, Operand::Copy(at.clone()), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        let (there, done) = (self.new_block(), self.new_block());
        self.branch(some, there, done);
        self.switch_to(there);
        self.assign(
            proj(&at, Proj::Deref(Ty::Ptr)),
            Rvalue::Use(Operand::Copy(held)),
        );
        self.goto(done);
        self.switch_to(done);
    }
}
