//! An element of an `any[]` or `unknown[]` read past the end is `undefined`, as in JavaScript: its
//! type can hold one (#2152). An array of another type stops there (`Oob`), or gives `undefined`
//! through a checked read where its type or the type expected has one (velt_sema
//! `checked_array_read`).
//!
//! The bounds test is that of any read. Its failing side makes the `undefined` in a temporary and
//! gives that place, so a read inside the array does nothing more.

use velt_sema::hir::{Nothing, TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::FnLower;
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Does reading an element past the end of an array of type `t` give `undefined` here (module
    /// docs)? Not in std, which reads its arrays as it states, nor of an array that may be
    /// `undefined` itself, whose read tells that (undefined_array.rs).
    pub(in crate::lower) fn undefined_past_end(&mut self, t: TyId) -> bool {
        // Code shared by the instances of a generic function doesn't know its element type.
        let elem = self.elem_ty(t);
        if self.cx.cur_def.is_some_and(|d| self.std_fn(d)) || self.cx.is_ph(elem) {
            return false;
        }
        // Not an `object` or a `Function`, which are held as an `any` is.
        let any = self.cx.hir.any_impl().map(|i| self.cx.hir.imp(i).iface);
        let holds = match self.cx.raw_kind(elem) {
            TyKind::Dyn(d, args) => {
                args.is_empty() && [any, self.cx.hir.unknown()].contains(&Some(*d))
            }
            _ => false,
        };
        holds && !self.cx.may_be_undefined_array(t)
    }

    /// The place of element `i` (of VIR int type `ity`) of the array at `arr`, or that of an
    /// `undefined`. Only for a read.
    pub(in crate::lower) fn elem_or_undefined(
        &mut self,
        arr: &Place,
        t: TyId,
        i: Operand,
        ity: Ty,
    ) -> Place {
        let elem = self.elem_ty(t);
        let vt = self.cx.ty(elem);
        let iu = self.cast_to(i, ity, Ty::U64);
        let iu = self.rvalue_temp(Ty::U64, Rvalue::Use(iu));
        let len = self.rvalue_temp(Ty::U64, Rvalue::Use(Self::arr_field(arr, 1)));
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, iu.clone(), len));
        let at = Place::local(self.temp(Ty::Ptr));
        let (inside, past, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(ok, inside, past);
        self.switch_to(past);
        let undefined = Place::local(self.temp(vt));
        self.any_nothing_into(Nothing::Undefined, &undefined);
        let a = self.addr(undefined);
        self.assign(at.clone(), Rvalue::Use(a));
        self.goto(done);
        self.switch_to(inside);
        let p = self.elem_place(arr, iu, elem);
        let a = self.addr(p);
        self.assign(at.clone(), Rvalue::Use(a));
        self.goto(done);
        self.switch_to(done);
        proj(&at, Proj::Deref(vt))
    }
}
