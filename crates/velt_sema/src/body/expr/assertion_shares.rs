//! Type assertions of a union place (`narrowing_casts.rs`) that give the member the union
//! holds, not a copy of it: TypeScript's assertion converts nothing, so `(p[0] as A).a = 8`,
//! `bump(p[0] as A)` and `return u as A | null` of a parameter reach the one object (#5039).

use crate::body::places::{is_place, set_place_mode};
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, UseMode};

use super::union_coerce::outer_mode;

impl FnCx<'_, '_> {
    /// `h` read by `Borrow` when it is a place moved out of a variable that doesn't own its
    /// value (a parameter, `this`, a capture, a `for...of` element): the assertion's match
    /// then binds a share of the member, the one object JavaScript returns (`return u as A`
    /// of a parameter, #5039), not a copy of its fields.
    pub(super) fn borrow_unowned(&self, mut h: hir::Expr) -> hir::Expr {
        if !is_place(&h) || outer_mode(&h) != Some(UseMode::Move) {
            return h;
        }
        let H::Local(l, _) = crate::body::places::root_expr(&h).kind else {
            return h;
        };
        if matches!(
            self.local_kind(l),
            LocalKind::Param | LocalKind::This | LocalKind::Capture | LocalKind::Elem
        ) {
            set_place_mode(&mut h, UseMode::Borrow);
        }
        h
    }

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
