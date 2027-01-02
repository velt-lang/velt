//! Comparisons and other operators with an `any` or `unknown` operand (crate::any;
//! hir_encodings.md "any and unknown"): `===` and `==` box both sides and compare them at run
//! time; other operators are refused.

use velt_common::{Diagnostic, Span};

use crate::any::Dynamic;
use crate::body::FnCx;
use crate::hir::{self, Intrinsic, Nothing, TyId, TyKind};

#[path = "loose_literals.rs"]
mod loose_literals;
#[path = "loose_unions.rs"]
mod loose_unions;

impl FnCx<'_, '_> {
    /// The type `any` (the prelude's interface); `None` without a prelude.
    pub(crate) fn any_ty(&mut self) -> Option<TyId> {
        let defs = self.cx.any?;
        Some(self.cx.ty.intern(TyKind::Dyn(defs.any, vec![])))
    }

    /// `s === null` / `s == undefined` (`word`) on a dynamic value `s`.
    pub(crate) fn dynamic_null_compare(
        &mut self,
        s: hir::Expr,
        word: &str,
        strict: bool,
        is_eq: bool,
        span: Span,
    ) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        let n = if word == "undefined" {
            Nothing::Undefined
        } else {
            Nothing::Null
        };
        let l = self.dynamic_operand(s, any);
        let r = self.dynamic_nothing(n, any, span);
        let i = if strict {
            Intrinsic::AnyStrictEq
        } else {
            Intrinsic::AnyLooseEq
        };
        let b = self.cx.ty.bool_;
        let test = self.intrinsic(i, vec![l, r], b, span);
        self.negated(test, !is_eq, span)
    }

    /// An operand of a dynamic comparison: an `any` or `unknown` as it is (the comparison
    /// only reads it), anything else boxed.
    pub(super) fn dynamic_operand(&mut self, h: hir::Expr, any: TyId) -> hir::Expr {
        if self.cx.dynamic(h.ty).is_some() {
            h
        } else {
            self.coerce(h, any)
        }
    }

    /// `l === r` / `l == r` (`negate`: `!==` / `!=`) where the checked type of an operand is
    /// `any` or `unknown`: both sides boxed (`Intrinsic::AnyStrictEq` / `AnyLooseEq`, whose
    /// lowering compares an object with a primitive through the hook `anyLooseEq`).
    pub(crate) fn dynamic_eq(
        &mut self,
        l: hir::Expr,
        r: hir::Expr,
        strict: bool,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        let l = self.compared_operand(l, any);
        let r = self.compared_operand(r, any);
        if !strict {
            // The hook's `TypeError`, of an object that converts to no primitive, goes to a
            // `catch` around the comparison (catch_any.rs).
            self.note_any_call();
            // An object against a primitive is the hook `anyLooseEq` (velt_vir
            // any_eq.rs), which reads its members through `any`.
            self.note_dyn_members();
        }
        let i = if strict {
            Intrinsic::AnyStrictEq
        } else {
            Intrinsic::AnyLooseEq
        };
        let b = self.cx.ty.bool_;
        let test = self.intrinsic(i, vec![l, r], b, span);
        self.negated(test, negate, span)
    }
}

impl FnCx<'_, '_> {
    /// An operator other than `==` / `===` with an `any` or `unknown` operand (phase 2 of
    /// #924 for `any`; `unknown` must be narrowed first).
    pub(crate) fn dynamic_operator(
        &mut self,
        op: &str,
        l: &hir::Expr,
        r: &hir::Expr,
        span: Span,
    ) -> hir::Expr {
        if [l.ty, r.ty]
            .iter()
            .any(|t| self.cx.dynamic(*t) == Some(Dynamic::Unknown))
        {
            self.unknown_use_error(span);
        } else if let Some(d) = [l.ty, r.ty]
            .iter()
            .filter_map(|t| self.cx.dynamic(*t))
            .find(|d| matches!(d, Dynamic::Object | Dynamic::Function))
        {
            // As in TypeScript (TS2362 / TS2365): only an `any` converts to a number.
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "the operator `{op}` cannot be applied to a value of type `{}`",
                        d.name()
                    ),
                    span,
                )
                .with_note("an arithmetic operand must be a number, an enum value or an `any`"),
            );
        } else {
            self.cx.error(
                Diagnostic::error(
                    format!("the operator `{op}` on an `any` value is not supported yet (#924)"),
                    span,
                )
                .with_note("convert the value to a typed one first: `(x as number) + 1`"),
            );
        }
        self.error_expr(span)
    }
}
