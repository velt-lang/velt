//! `x === (false as unknown as T)`: whether a value that its type says is a `T` is `false` after all.
//! The result of the assertion goes nowhere but into the comparison, which holds or not for any two
//! values, so the literal is compared as the `unknown` it is asserted from: no `T` is made of it,
//! which it isn't (#6097).

use velt_syntax::ast;

use super::callables::is_top;
use super::method_value::is_path;
use super::object_builtins::strip_parens;
use crate::body::FnCx;
use crate::hir::TyKind;

/// `e` = `inner as T` with `inner` = `value as unknown`: `inner`, `value` and `T`.
fn asserted(e: &ast::Expr) -> Option<(&ast::Expr, &ast::Expr, &ast::TypeExpr)> {
    let ast::ExprKind::Cast { expr: inner, ty } = &strip_parens(e).kind else {
        return None;
    };
    let inner = strip_parens(inner);
    let ast::ExprKind::Cast { expr, ty: from } = &inner.kind else {
        return None;
    };
    (is_top(from) && !is_top(ty)).then(|| (inner, strip_parens(expr), ty))
}

/// A literal, a negative number or `undefined`.
fn is_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => matches!(strip_parens(expr).kind, ast::ExprKind::Lit(_)),
        ast::ExprKind::Ident(i) => i.name == "undefined",
        _ => false,
    }
}

impl FnCx<'_, '_> {
    /// `false as unknown` of `e` = `false as unknown as T`: for a literal, and for a variable or
    /// a path of fields that holds a string, a number or a `boolean` where `T` is an object.
    pub(crate) fn sentinel<'e>(&mut self, e: &'e ast::Expr) -> Option<&'e ast::Expr> {
        let (inner, value, target) = asserted(e)?;
        if is_literal(value) {
            return Some(inner);
        }
        let scalar = [self.cx.ty.str_, self.cx.ty.bool_, self.cx.ty.f64];
        if !is_path(value) || !self.peek_ty(value).is_some_and(|t| scalar.contains(&t)) {
            return None;
        }
        // Resolved again (with its errors) where the assertion is checked.
        let mark = self.cx.diags.len();
        let target = self.resolve(target);
        self.cx.diags.truncate(mark);
        let target = self.cx.ty.core(target).unwrap_or(target);
        let object = self.cx.is_object_type(target)
            || matches!(self.cx.ty.kind(target), TyKind::Array(_) | TyKind::Map(..));
        object.then_some(inner)
    }
}
