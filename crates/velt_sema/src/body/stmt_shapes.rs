//! Shapes of statements and expressions the statement checks look for (`[]`, `void e`,
//! `super(args);`, the closure an expression creates).

use velt_syntax::ast;

use crate::hir;

/// `[]` (possibly parenthesized).
pub(super) fn is_empty_array(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Array(xs) => xs.is_empty(),
        ast::ExprKind::Paren(inner) => is_empty_array(inner),
        _ => false,
    }
}

/// `void e` (possibly parenthesized), without the parentheses.
pub(crate) fn void_op(e: &ast::Expr) -> Option<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Paren(inner) => void_op(inner),
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Void,
            ..
        } => Some(e),
        _ => None,
    }
}

/// Is `s` the statement `super(args);`?
pub(super) fn is_super_call(s: &ast::Stmt) -> bool {
    let ast::StmtKind::Expr(e) = &s.kind else {
        return false;
    };
    matches!(&e.kind, ast::ExprKind::Call { callee, .. } if matches!(callee.kind, ast::ExprKind::Super))
}

/// The closure `h` creates: a closure expression, or a block whose value is one (a method
/// value read from a `let` local or a field: `{ let <bound receiver> = o; closure }`).
pub(crate) fn closure_def(h: &hir::Expr) -> Option<crate::hir::DefId> {
    match &h.kind {
        hir::ExprKind::Closure(d) => Some(*d),
        hir::ExprKind::Block(b) => b.value.as_deref().and_then(closure_def),
        _ => None,
    }
}
