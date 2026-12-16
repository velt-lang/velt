//! Type assertions of a union place (`narrowing_casts.rs`) that give the member the union
//! holds, not a copy of it: TypeScript's assertion converts nothing, so `(p[0] as A).a = 8`
//! and `bump(p[0] as A)` reach the one object (#5039).

use crate::body::places::is_place;
use crate::body::FnCx;
use crate::hir::{self, Intrinsic, UseMode};

use super::union_coerce::outer_mode;

impl FnCx<'_, '_> {
    /// `v`, a member bound by `Borrow` out of a union place, shared when it is an object type
    /// or array: it is the one value the union holds (`bump(p[0] as A)` writes it, #5039), and
    /// a copy of its fields would be another.
    pub(super) fn share_borrowed(&mut self, v: hir::Expr) -> hir::Expr {
        let object = self.adt_of(v.ty).is_some() || self.cx.ty.array_elem(v.ty).is_some();
        if !object || !is_place(&v) || outer_mode(&v) != Some(UseMode::Borrow) {
            return v;
        }
        let (ty, span) = (v.ty, v.span);
        self.intrinsic(Intrinsic::Share, vec![v], ty, span)
    }
}
