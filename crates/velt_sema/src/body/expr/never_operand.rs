//! An operand of type `never` (`boom()[0]`, `"a" in boom()`, `await boom()`, `[...boom()]`):
//! TypeScript accepts it in any position, as `never` converts to every type, and JavaScript
//! evaluates the operands before it, then it, which never gives a value. Where a construct has
//! nothing to build for such an operand, the expression is those operands and then it, of type
//! `never`, instead of an error expression that would drop the call (#4476); lowering stops at
//! it (`velt_vir`'s `never_operand.rs`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, StmtKind as S};

impl FnCx<'_, '_> {
    /// The expression for a construct whose operand `h` is of a bottom type: `before` (the
    /// operands evaluated ahead of it, in order) and then `h` when it is `never`; an error
    /// expression when it is an error, which was reported where it was made.
    pub(crate) fn bottom_operand(
        &mut self,
        before: Vec<hir::Expr>,
        h: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let never = self.cx.ty.never;
        if h.ty != never {
            return self.error_expr(span);
        }
        if before.is_empty() {
            return h;
        }
        let stmts = (before.into_iter())
            .map(|b| hir::Stmt {
                span: b.span,
                kind: S::Expr(b),
            })
            .collect();
        let b = super::accessor_rmw::block(stmts, Some(h), span);
        self.mk(H::Block(b), never, span)
    }

    /// An array literal whose spreads give no element type, the first of them (`elems[at]`)
    /// one of a value that never comes (`h`, `[f(), ...boom()]`): the elements before it, then
    /// it. A spread before it was reported; the elements after it are checked, and never run.
    pub(super) fn spread_never(
        &mut self,
        elems: &[ast::Expr],
        at: usize,
        h: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let plain = |e: &ast::Expr| !matches!(e.kind, ast::ExprKind::Spread(_));
        let before = (elems[..at].iter().filter(|e| plain(e)))
            .map(|e| self.expr(e, None, Want::Move))
            .collect();
        for e in elems[at + 1..].iter().filter(|e| plain(e)) {
            self.expr(e, None, Want::Move);
        }
        self.bottom_operand(before, h, span)
    }
}
