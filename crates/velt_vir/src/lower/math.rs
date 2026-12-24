//! The number intrinsics that are one math operation (`Math.sqrt`, `floor`, …).

use velt_sema::hir::{self, Intrinsic};

use super::FnLower;
use crate::math::MathOp;
use crate::vir::{Intrinsic as V, Operand, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// `i` of the number `a`, given back in `a`'s type: of an `f32` the f32 operation, which
    /// gives the bits of the f64 one rounded once; of another type computed as an `f64`.
    pub(super) fn math(&mut self, i: Intrinsic, a: &hir::Expr) -> Operand {
        let op = match i {
            Intrinsic::Sqrt => MathOp::Sqrt,
            Intrinsic::Floor => MathOp::Floor,
            Intrinsic::Ceil => MathOp::Ceil,
            Intrinsic::Round => MathOp::Round,
            Intrinsic::Trunc => MathOp::Trunc,
            _ => MathOp::Abs,
        };
        let v = self.expr(a);
        let from = self.vty(a.ty);
        if let (Ty::F32, Some(op)) = (from, op.on_f32()) {
            return self.math_op(op, vec![v]);
        }
        let v = self.cast_to(v, from, Ty::F64);
        let r = self.math_op(op, vec![v]);
        self.cast_to(r, Ty::F64, from)
    }

    /// The math operation `op` of `args`, its extern declared (vir.rs invariant 12).
    pub(super) fn math_op(&mut self, op: MathOp, args: Vec<Operand>) -> Operand {
        let (params, ret) = op.signature();
        self.cx.extern_sym(op.symbol(), params.to_vec(), ret, false);
        self.rvalue_temp(ret, Rvalue::Intrinsic(V::Math(op), args))
    }
}
