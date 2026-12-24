//! The variable an assignment's target starts from, when the value assigned replaces it
//! (`a.next = a.prev = a = v`): the target names the object the variable held before.

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir;

/// Does `value` assign, update or delete the variable the path `t` starts from or anything under it?
pub(super) fn writes_under_root(t: &ast::Expr, value: &ast::Expr) -> bool {
    struct Writes<'n>(Option<&'n str>, bool);
    impl<'e> velt_syntax::visit::Visit<'e> for Writes<'_> {
        fn expr(&mut self, e: &'e ast::Expr) {
            let target = match &e.kind {
                ast::ExprKind::Assign { target, .. } | ast::ExprKind::Update { target, .. } => {
                    target
                }
                ast::ExprKind::Unary {
                    op: ast::UnaryOp::Delete,
                    expr,
                } => expr,
                _ => return,
            };
            self.1 |= root_name(target).map(|(n, _)| n) == self.0;
        }
    }
    let mut w = Writes(root_name(t).map(|(n, _)| n), false);
    velt_syntax::visit::walk_expr(value, &mut w);
    w.1
}

/// Does `value` assign the variable target `t` starts from
/// (`l.next = l = v`)? Then `t` names another place after it. An assignment in a
/// function it makes counts too.
pub(super) fn reassigns_root(t: &ast::Expr, value: &ast::Expr) -> bool {
    struct Sets<'n>(&'n str, bool);
    impl<'e> velt_syntax::visit::Visit<'e> for Sets<'_> {
        fn expr(&mut self, e: &'e ast::Expr) {
            if let ast::ExprKind::Assign { target, .. } | ast::ExprKind::Update { target, .. } =
                &e.kind
            {
                self.1 |= root_name(target).is_some_and(|(n, whole)| whole && n == self.0);
            }
        }
    }
    let Some((name, false)) = root_name(t) else {
        return false;
    };
    let mut v = Sets(name, false);
    velt_syntax::visit::walk_expr(value, &mut v);
    v.1
}

/// The variable path `e` starts from, and whether it is all of `e`.
fn root_name(e: &ast::Expr) -> Option<(&str, bool)> {
    match &e.kind {
        ast::ExprKind::Ident(n) => Some((&n.name, true)),
        ast::ExprKind::Paren(x) => root_name(x),
        ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } => {
            root_name(object).map(|(n, _)| (n, false))
        }
        _ => None,
    }
}

impl FnCx<'_, '_> {
    /// Path `t` from a variable, with what the variable holds now bound first.
    pub(super) fn bind_start(&mut self, t: &ast::Expr, stmts: &mut Vec<hir::Stmt>) -> ast::Expr {
        let mut out = t.clone();
        match &mut out.kind {
            ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } => {
                **object = self.bind_start(object, stmts);
                out
            }
            ast::ExprKind::Paren(x) => self.bind_start(x, stmts),
            _ => {
                let ty = self.peeked(t).ty;
                match self.cx.ty.kind(ty) {
                    hir::TyKind::Tuple(_) => self.bind_tuple(t, stmts),
                    _ => self.bind_hoisted(t, stmts),
                }
            }
        }
    }
}
