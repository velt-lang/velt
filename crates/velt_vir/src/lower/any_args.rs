//! The argument buffer of a call through `any`: the place of one argument, and dropping the
//! arguments a callee does not take (any_glue.rs converts them to parameters).

use super::glue::Glue;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The `any` argument `i` (a `u64` operand) of the buffer `argv`.
    pub(super) fn any_arg_place(&mut self, argv: vir::Local, i: Operand) -> Place {
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let (size, _) = self.cx.size_align(vt);
        let off = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, i, cint(size as i128, Ty::U64)),
        );
        let base = Operand::Copy(Place::local(argv));
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, base, off));
        let pp = self.operand_place(p, Ty::Ptr);
        proj(&pp, Proj::Deref(vt))
    }

    /// Drop the arguments `from..argc` of `argv`.
    pub(super) fn any_drop_args(&mut self, argv: vir::Local, from: u64, argc: vir::Local) {
        self.any_drop_args_from(argv, cint(from as i128, Ty::U64), argc);
    }

    /// [`Self::any_drop_args`] from an index known only when the program runs: a call of the one
    /// function that does it.
    pub(super) fn any_drop_args_from(&mut self, argv: vir::Local, from: Operand, argc: vir::Local) {
        let any = self.cx.any_ty();
        let [argv, argc] = [argv, argc].map(|l| Operand::Copy(Place::local(l)));
        self.call_glue(Glue::AnyDropArgs, any, vec![argv, from, argc]);
    }

    /// The body of `Glue::AnyDropArgs`: the arguments `i..argc` of `argv` dropped.
    pub(super) fn drop_args_body(&mut self, argv: vir::Local, i: vir::Local, argc: vir::Local) {
        let any = self.cx.any_ty();
        let i = Place::local(i);
        let (head, body, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        let n = Operand::Copy(Place::local(argc));
        let more = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Lt, Operand::Copy(i.clone()), n),
        );
        self.branch(more, body, exit);
        self.switch_to(body);
        let ap = self.any_arg_place(argv, Operand::Copy(i.clone()));
        self.drop_glue(ap, any);
        let next = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Add, Operand::Copy(i.clone()), cint(1, Ty::U64)),
        );
        self.assign(i, Rvalue::Use(next));
        self.goto(head);
        self.switch_to(exit);
        self.terminate(vir::Terminator::Return(super::unit()));
    }
}
