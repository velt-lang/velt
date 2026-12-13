//! Small helpers every part of lowering uses: an internal error, and the constant operands
//! `()`, an integer and a function's address.

use crate::vir::{Const, FuncId, Operand, Ty};

/// Internal-compiler-error: lowering was handed something sema should never produce.
pub(super) fn ice(msg: impl std::fmt::Display) -> ! {
    crate::refusing::ice(msg)
}

pub(super) fn unit() -> Operand {
    Operand::Const(Const::Unit, Ty::Unit)
}

pub(super) fn cint(v: i128, ty: Ty) -> Operand {
    Operand::Const(Const::Int(v), ty)
}

pub(super) fn cfunc(f: FuncId) -> Operand {
    Operand::Const(Const::Func(f), Ty::Ptr)
}
