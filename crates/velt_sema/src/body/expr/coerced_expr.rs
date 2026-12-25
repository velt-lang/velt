//! An expression checked against the type its place has.

use velt_syntax::ast;

use super::setters;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// Check `e` against `exp`, converting (`WrapSome`/`Upcast`/`ToDyn`) or reporting a mismatch.
    pub fn expr_coerce(&mut self, e: &ast::Expr, exp: TyId, want: Want) -> hir::Expr {
        // A `null` cast to `T | undefined` is that `null` as an `any` (cast_null.rs).
        if self.cx.dynamic(exp).is_some() || self.cx.ty.nothing_of(exp) == Some(hir::Nothing::Both)
        {
            let null = |s: &mut Self| {
                let null = setters::synth(ast::ExprKind::Lit(ast::Lit::Null), e.span);
                s.expr_coerce(&null, exp, Want::Move)
            };
            if let Some(h) = self.or_cast_null(e, null, |s, e| s.expr_coerce(e, exp, want)) {
                return h;
            }
        }
        let h = match self.adapted_fn_value(e, exp) {
            Some(h) => h,
            None => self.expr(e, Some(exp), want),
        };
        self.coerce(h, exp)
    }

    /// [`Self::expr_coerce`] of the first value of a variable of type `exp`, which narrows it.
    pub(crate) fn initial_value(&mut self, e: &ast::Expr, exp: TyId) -> hir::Expr {
        // (`adapted_fn_value` and `or_cast_null` have no call of an overloaded function.)
        let call = matches!(e.kind, ast::ExprKind::Call { .. } | ast::ExprKind::Await(_));
        if !call || !self.narrows_when_stored(exp) {
            return self.expr_coerce(e, exp, Want::Move);
        }
        let h = self.expr(e, Some(exp), Want::Move);
        let h = self.stored_overload(h, exp);
        self.coerce(h, exp)
    }
}
