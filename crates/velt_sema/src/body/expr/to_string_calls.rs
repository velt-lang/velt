//! Calls of `toString` that are written another way.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, TyKind};

impl FnCx<'_, '_> {
    /// `x.toString()` on a union (#1275): every member has it, and on each of them it gives
    /// what `String(x)` does (a class's own `toString`, a primitive's text), so it is written
    /// as `String(x)`. `Err` gives `recv` back for a type that is not such a union (an array
    /// member is written as `String(x)` writes an array only outside a union).
    pub(super) fn union_to_string(
        &mut self,
        recv: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(members) = self.cx.union_members(recv.ty) else {
            return Err(recv);
        };
        let plain = members.iter().all(|&m| {
            !matches!(self.cx.ty.kind(m), TyKind::Array(_))
                && self.cx.ty.nothing_of(m).is_none()
                && self.cx.dynamic(m).is_none()
        });
        if !plain {
            return Err(recv);
        }
        let part = self.js_text(recv, "`x.toString()`");
        Ok(self.concat_parts(vec![part], span))
    }
}

/** Is `e` an integer literal of 2 to 36, a radix `toString` always takes? */
pub(super) fn radix_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => radix_literal(inner),
        ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => (2..=36).contains(&value.get()),
        _ => false,
    }
}
