//! `===` and `typeof` of a type parameter that is velt/math's `BigInt` (the type `bigint`, #1088):
//! a bigint is a value in JavaScript, so `p === q` of a `T` (`Intrinsic::Same`) compares the
//! numbers, through the class's `compareTo` (its `Comparable<BigInt>` implementation), where
//! another class compares by identity; sema does the same where the type is known. `typeof` is
//! `"bigint"` (param_any.rs).

use velt_sema::hir::{self, TyId, TyKind};

use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Rvalue, Ty};

/// The qualified name of velt/math's `BigInt`.
const BIGINT: &str = velt_common::std_item!(math_bigint, "BigInt");

impl FnLower<'_, '_> {
    /// Is the concrete type `t` velt/math's `BigInt`?
    pub(super) fn is_bigint(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return false;
        };
        matches!(self.cx.hir.def(d), hir::Def::Adt(a) if a.name == BIGINT)
    }

    /// `a === b` (`Intrinsic::Same`) of two bigints at two places: `a.compareTo(b) == 0`, where
    /// sema left the comparison to lowering (a type parameter that is `BigInt` in this instance).
    /// `None` without a `Comparable` implementation to call.
    pub(super) fn bigint_same(&mut self, a: &Place, b: &Place, t: TyId) -> Option<Operand> {
        let (index, slot) = self.compare_to_impl(t)?;
        let (def, targs) = self.cx.impl_method(index, t, slot);
        let args = vec![Operand::Copy(a.clone()), Operand::Copy(b.clone())];
        let c = self.call_def(def, targs, args, &[]);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, c, cint(0, Ty::I64))))
    }

    /// The `Comparable` implementation for `t` and its `compareTo` slot.
    fn compare_to_impl(&self, t: TyId) -> Option<(u32, u32)> {
        let hir = self.cx.hir;
        hir.impls.iter().enumerate().find_map(|(k, imp)| {
            let hir::Def::Interface(i) = hir.def(imp.iface) else {
                return None;
            };
            if imp.ty != t || !i.name.ends_with("Comparable") {
                return None;
            }
            let slot = i.methods.iter().position(|m| m.name == "compareTo")?;
            Some((k as u32, slot as u32))
        })
    }
}
