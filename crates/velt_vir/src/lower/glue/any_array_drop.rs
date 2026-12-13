//! The drop of an `any[]` that `any` values hold, in a loop (#4822). An `any` holding an `any[]`
//! holding an `any` …: dropped level by level through each element's table, a chain of them
//! nests one drop per level and overflows the stack a few hundred thousand levels deep.
//!
//! This glue drops such an array's elements in one loop: an element whose table is this type's
//! own (an `any` holding an `any[]`) is released, and when that was its last reference, its box
//! goes on a stack of boxes to drop next instead of being dropped inside this one. The stack is
//! linked through the boxes' count words, which nothing reads once the last reference is gone, so
//! it allocates nothing; an element of another type drops as it would anyway (a class, an object
//! type, a `Map`: those that can nest are bracketed, drop_depth.rs). A program's arrays of `any`
//! pay one comparison of each element's table more than before, and skip the call through it
//! when the element is such an array.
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
            && self.cx.hir.any_impl.is_some()
            && self.cx.facts.dyn_types.contains(&ty)
            && !self.cx.lock_counted(ty)
            && !self.cx.freezable(ty)
            && !self.cx.weak_capable(ty)
            && !self.cx.proxiable(ty)
    }

    /// The drop of the `any[]` box at `place`: its reference released as any box's, and the
    /// loop (`Glue::AnyArrayLoop`, out of line) when that was the last one (module docs).
    pub(super) fn drop_any_array(&mut self, place: &Place, ty: TyId) {
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        let b = p.clone();
        self.release_of(p, ty, false, |lw| {
            lw.call_glue(Glue::AnyArrayLoop, ty, vec![b]);
        });
        self.goto(done);
        self.switch_to(done);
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
                let next_elem = lw.new_block();
                // An element with no table holds nothing; else its drop entry, compared with
                // this type's own.
                let vt = lw.rvalue_temp(
                    Ty::Ptr,
                    Rvalue::Use(Operand::Copy(proj(&ep, Proj::Field(1)))),
                );
                let has = lw.non_null(vt.clone());
                lw.when(has, next_elem);
                let f = lw.dispatch(vt, SLOT_DROP);
                let same =
                    lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, f.clone(), own.clone()));
                let (nested, other) = (lw.new_block(), lw.new_block());
                lw.branch(same, nested, other);
                lw.switch_to(nested);
                // An `any` holding an `any[]`: its data is the array's box.
                let b = lw.rvalue_temp(
                    Ty::Ptr,
                    Rvalue::Use(Operand::Copy(proj(&ep, Proj::Field(0)))),
                );
                let bn = lw.non_null(b.clone());
                lw.when(bn, next_elem);
                let pushed = b.clone();
                lw.release_of(b, ty, false, |lw| {
                    // Its last reference: onto the stack, linked through its count word.
                    let link = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Cast(Operand::Copy(Place::local(stack)), Ty::U64),
                    );
                    let c = lw.count_place(pushed.clone());
                    lw.assign(c, Rvalue::Use(link));
                    lw.assign(Place::local(stack), Rvalue::Use(pushed));
                });
                lw.goto(next_elem);
                lw.switch_to(other);
                let data = Operand::Copy(proj(&ep, Proj::Field(0)));
                lw.call_entry(f, vec![data], vec![Ty::Ptr], Ty::Unit);
                lw.goto(next_elem);
                lw.switch_to(next_elem);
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
