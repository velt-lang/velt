//! `a && b;`, `a || b;` and `a ?? b;` as statements (#4532): the value is dropped, so each is
//! the `if` it stands for, `if (a) b;`, `if (!a) b;` and `if (a == null) b;`, with `b` a
//! statement of its own (a call that returns `void`, an assignment, another such chain). `a` is
//! tested and narrows `b` as an `if`'s condition does.

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::block;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H};

impl FnCx<'_, '_> {
    /// The statement `e` when it is `lhs op rhs;` (`op` is `&&`, `||` or `??`, also in
    /// parentheses), checked as the `if` it stands for (module docs); `None` for any other.
    pub(crate) fn logical_stmt(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        let mut e = e;
        while let ast::ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let ast::ExprKind::Binary {
            op: op @ (ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish),
            lhs,
            rhs,
        } = &e.kind
        else {
            return None;
        };
        Some(self.logical_if(*op, lhs, rhs, e.span))
    }

    /// `lhs op rhs;` as `if (test) rhs;`, the statement at `span`.
    fn logical_if(
        &mut self,
        op: ast::BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let made = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: lhs.span,
        };
        let test = match op {
            ast::BinaryOp::And => lhs.clone(),
            ast::BinaryOp::Or => made(ast::ExprKind::Unary {
                op: ast::UnaryOp::Not,
                expr: Box::new(lhs.clone()),
            }),
            _ => made(ast::ExprKind::Binary {
                op: ast::BinaryOp::Eq,
                lhs: Box::new(lhs.clone()),
                rhs: Box::new(made(ast::ExprKind::Lit(ast::Lit::Null))),
            }),
        };
        let (when_true, _) = self.narrowing(&test);
        let c = self.cond(&test);
        let c = self.primitive_guard(&test, c);
        let r = self.scoped(&when_true, |s| s.expr_stmt(rhs));
        let unit = self.cx.ty.unit;
        let run = hir::Stmt {
            kind: hir::StmtKind::Expr(r),
            span: rhs.span,
        };
        let then = self.mk(H::Block(block(vec![run], None, span)), unit, span);
        let els = self.mk(H::Block(block(vec![], None, span)), unit, span);
        let kind = H::If {
            cond: Box::new(c),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, unit, span)
    }
}
