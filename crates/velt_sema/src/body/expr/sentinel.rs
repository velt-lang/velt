//! `x === (false as unknown as T)`: whether a value that its type says is a `T` is `false` after all.
//! The result of the assertion goes nowhere but into the comparison, which holds or not for any two
//! values, so the literal is compared as the `unknown` it is asserted from: no `T` is made of it,
//! which it isn't (#6097).

use velt_syntax::ast;

use super::callables::is_top;
use super::object_builtins::strip_parens;

/// `false as unknown` of `e` = `false as unknown as T`, for any literal and `undefined`.
pub(super) fn sentinel(e: &ast::Expr) -> Option<&ast::Expr> {
    let ast::ExprKind::Cast { expr: inner, ty } = &strip_parens(e).kind else {
        return None;
    };
    let inner = strip_parens(inner);
    let ast::ExprKind::Cast { expr, ty: from } = &inner.kind else {
        return None;
    };
    let literal = match &strip_parens(expr).kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Ident(i) => i.name == "undefined",
        _ => false,
    };
    (literal && is_top(from) && !is_top(ty)).then_some(inner)
}
