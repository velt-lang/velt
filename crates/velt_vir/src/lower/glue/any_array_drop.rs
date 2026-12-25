//! The drop of an `any[]` that `any` values hold, without a frame per level (#4822). An `any`
//! holding an `any[]` holding an `any` …: dropped level by level through each element's table,
//! a chain of them nests one drop per level and overflows the stack a few hundred thousand levels
//! deep.
//!
//! The array's own drop is a boxed array's (`drop_boxed`, its elements in a loop inline), so its
//! box is never handed to a call and velt_opt's `heap_sroa` still keeps an array whose whole life
//! is in one function in registers. Each element drops through its table's drop entry, except
//! one whose entry is this type's own (an `any` holding an `any[]`): that one is released, and on
//! its last reference its box goes to `Glue::AnyArrayLoop` (out of line). That loop drops the box
//! and every `any[]` box it holds the last reference of: those go on a stack linked through their
//! count words, which nothing reads once the last reference is gone, so nothing nests and
//! nothing is allocated. Elements of other types drop as before (a class, an object type, a
//! `Map`: those that can nest are bracketed, drop_depth.rs).
//!
//! Only for an `any[]` counted plainly (not lock-counted, freezable, weak-capable or a proxy
//! target): the others keep the plain glue.

use velt_sema::hir::{TyId, TyKind};

use super::{Glue, SLOT_DROP};
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, unit, DropEntry, FnLower, Work};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Is `ty` an `any[]` that `any` values hold, whose drop glue [`Self::drop_any_array`] is?
    pub(super) fn any_array_in_loop(&mut self, ty: TyId) -> bool {
        let TyKind::Array(e) = self.cx.kind(ty) else {
            return false;
        };
        let any_elems = matches!(self.cx.kind(e), TyKind::Dyn(..));
        any_elems
            && self.cx.boxed(ty)
            && self.cx.hir.any_impl().is_some()
            && self.cx.held_as_any(ty)
            && !self.cx.lock_counted(ty)
            && !self.cx.freezable(ty)
            && !self.cx.weak_capable(ty)
            && !self.cx.proxiable(ty)
    }

    /// The drop of the `any[]` box at `place`, as any boxed array's (`drop_boxed`): its own box
    /// is never handed on, so an array whose whole life is in one function still lives in
    /// registers (velt_opt `heap_sroa`). Only an element holding the last reference of another
    /// `any[]` goes to the loop (`Glue::AnyArrayLoop`, out of line), which drops that one and
    /// the ones it holds (module docs).
    pub(super) fn drop_any_array(&mut self, place: &Place, ty: TyId) {
        let TyKind::Array(e) = self.cx.kind(ty) else {
            return;
        };
        if self.cx.tracked_class(ty) {
            return self.release_box(place, ty, |lw, b| {
                lw.call_glue(Glue::AnyArrayLoop, ty, vec![b]);
            });
        }
        let own = cfunc(self.cx.func(Work::Glue(Glue::DynDrop, ty)));
        self.drop_boxed(place, ty, |lw, v| {
            let arr = v.clone();
            lw.view_drop(v, e, |lw| {
                let k = lw.temp(Ty::U64);
                lw.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
                let rest = lw.temp(Ty::U64);
                let len = Operand::Copy(proj(&arr, Proj::Field(1)));
                lw.count_loop(k, len, |lw, k| {
                    let next = Rvalue::Binary(BinOp::Add, k.clone(), cint(1, Ty::U64));
                    lw.assign(Place::local(rest), next);
                    let held = lw.pads.popped.len();
                    lw.pads.popped.push(DropEntry::ConsumedArray {
                        arr: arr.clone(),
                        next: rest,
                        elem: e,
                    });
                    let ep = lw.elem_place(&arr, k, e);
                    lw.drop_any_elem(ep, ty, own.clone(), |lw, b| {
                        lw.call_glue(Glue::AnyArrayLoop, ty, vec![b]);
                    });
                    lw.pads.popped.truncate(held);
                });
                lw.free_buffer(&arr, e);
            });
        });
    }

    /// Drop the `any` element at `ep` of an `any[]` of type `ty`: through its table's drop entry,
    /// unless that entry is `own` (the element holds an `any[]`), whose box `last` gets when this
    /// was its last reference.
    fn drop_any_elem(
        &mut self,
        ep: Place,
        ty: TyId,
        own: Operand,
        last: impl FnOnce(&mut Self, Operand),
    ) {
        let next_elem = self.new_block();
        // An element with no table holds nothing.
        let vt = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&ep, Proj::Field(1)))),
        );
        let has = self.non_null(vt.clone());
        self.when(has, next_elem);
        let f = self.dispatch(vt, SLOT_DROP);
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, f.clone(), own));
        let (nested, other) = (self.new_block(), self.new_block());
        self.branch(same, nested, other);
        self.switch_to(nested);
        // An `any` holding an `any[]`: its data is the array's box.
        let b = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&ep, Proj::Field(0)))),
        );
        let bn = self.non_null(b.clone());
        self.when(bn, next_elem);
        let given = b.clone();
        self.release_of(b, ty, false, |lw| last(lw, given));
        self.goto(next_elem);
        self.switch_to(other);
        let data = Operand::Copy(proj(&ep, Proj::Field(0)));
        self.call_entry(f, vec![data], vec![Ty::Ptr], Ty::Unit);
        self.goto(next_elem);
        self.switch_to(next_elem);
    }

    /// `Glue::AnyArrayLoop`: drop the `any[]` box `b`, whose last reference this is, and the
    /// `any[]` boxes it holds the last reference of, in one loop (module docs).
    pub(super) fn any_array_loop_body(&mut self, b: vir::Local, ty: TyId) {
        let TyKind::Array(e) = self.cx.kind(ty) else {
            self.terminate(Terminator::Return(unit()));
            return;
        };
        let payload = self.cx.payload_ty(ty);
        // This type's own drop entry, which an element's table has when the element holds an
        // `any[]` (its table's, `vtable.rs`): named as a function, not as the table (naming a
        // table makes its other glue).
        let own = cfunc(self.cx.func(Work::Glue(Glue::DynDrop, ty)));
        let p = Operand::Copy(Place::local(b));
        let lw = self;
        if lw.cx.tracked_class(ty) {
            lw.untrack(p.clone(), false);
        }
        {
            // The box being dropped, and the stack of boxes still to drop (0: none).
            let cur = lw.temp(Ty::Ptr);
            let stack = lw.temp(Ty::Ptr);
            lw.assign(Place::local(cur), Rvalue::Use(p));
            lw.assign(Place::local(stack), Rvalue::Use(cint(0, Ty::Ptr)));
            let (head, exit) = (lw.new_block(), lw.new_block());
            lw.goto(head);
            lw.switch_to(head);
            let cp = lw.operand_place(Operand::Copy(Place::local(cur)), Ty::Ptr);
            let arr = proj(&cp, Proj::Deref(payload));
            let k = lw.temp(Ty::U64);
            lw.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
            let rest = lw.temp(Ty::U64);
            let len = Operand::Copy(proj(&arr, Proj::Field(1)));
            lw.count_loop(k, len, |lw, k| {
                let next = Rvalue::Binary(BinOp::Add, k.clone(), cint(1, Ty::U64));
                lw.assign(Place::local(rest), next);
                // An element's drop that panics leaves the elements after it and the buffer to
                // the pad, as `drop_array` does (the boxes on the stack are left).
                let held = lw.pads.popped.len();
                lw.pads.popped.push(DropEntry::ConsumedArray {
                    arr: arr.clone(),
                    next: rest,
                    elem: e,
                });
                let ep = lw.elem_place(&arr, k, e);
                lw.drop_any_elem(ep, ty, own.clone(), |lw, pushed| {
                    // Its last reference: onto the stack, linked through its count word.
                    let link = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Cast(Operand::Copy(Place::local(stack)), Ty::U64),
                    );
                    if lw.cx.tracked_class(ty) {
                        lw.untrack(pushed.clone(), false);
                    }
                    let c = lw.count_place(pushed.clone());
                    lw.assign(c, Rvalue::Use(link));
                    lw.assign(Place::local(stack), Rvalue::Use(pushed));
                });
                lw.pads.popped.truncate(held);
            });
            lw.free_buffer(&arr, e);
            lw.counted_free(Operand::Copy(Place::local(cur)), payload);
            // The next box on the stack, if any.
            let top = Operand::Copy(Place::local(stack));
            let more = lw.non_null(top.clone());
            let pop = lw.new_block();
            lw.branch(more, pop, exit);
            lw.switch_to(pop);
            lw.assign(Place::local(cur), Rvalue::Use(top.clone()));
            let c = lw.count_place(top);
            let below = lw.rvalue_temp(Ty::Ptr, Rvalue::Cast(Operand::Copy(c), Ty::Ptr));
            lw.assign(Place::local(stack), Rvalue::Use(below));
            lw.goto(head);
            lw.switch_to(exit);
            lw.terminate(Terminator::Return(unit()));
        }
    }
}
