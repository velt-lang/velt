//! The number intrinsics that are one runtime call (`Math.sqrt`, `floor`, …).

use velt_sema::hir::{self, Intrinsic};

use super::rt::Rt;
use super::FnLower;
use crate::vir::{Operand, Place, Ty};

impl FnLower<'_, '_> {
    /// `i` of the number `a`, computed as an `f64` and given back in `a`'s type.
    pub(super) fn math(&mut self, i: Intrinsic, a: &hir::Expr) -> Operand {
        let r = match i {
            Intrinsic::Sqrt => Rt::Sqrt,
            Intrinsic::Floor => Rt::Floor,
            Intrinsic::Ceil => Rt::Ceil,
            Intrinsic::Round => Rt::Round,
            Intrinsic::Trunc => Rt::Trunc,
            _ => Rt::FAbs,
        };
        let v = self.expr(a);
        let from = self.vty(a.ty);
        let v = self.cast_to(v, from, Ty::F64);
        let d = self.temp(Ty::F64);
        self.call_rt(r, vec![v], Some(Place::local(d)));
        self.cast_to(Operand::Copy(Place::local(d)), Ty::F64, from)
    }
}
