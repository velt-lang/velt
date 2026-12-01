//! The comma operator: `a, b, …` evaluates its operands left to right and gives the last one's
//! value. The operands before the last are expression statements (their values are dropped);
//! as a statement, every operand is one.

use velt_common::Span;
use velt_syntax::ast;

use super::{FnCx, Want};
use crate::hir::{self, ExprKind as H, StmtKind as S};

impl FnCx<'_, '_> {
    /// `a, b, …` whose value is dropped: each operand is an expression statement.
    pub(super) fn dropped_comma(&mut self, items: &[ast::Expr], span: Span) -> hir::Expr {
        let (mut stmts, mut ty) = (vec![], self.cx.ty.unit);
        for e in items {
            let h = self.expr_stmt(e);
            if h.ty == self.cx.ty.never {
                ty = h.ty;
            }
            Self::push(&mut stmts, S::Expr(h), e.span);
        }
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// `a, b, …`: the operands but the last are dropped, in order; the value is the last one's.
    pub(crate) fn comma(
        &mut self,
        items: &[ast::Expr],
        exp: Option<hir::TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let Some((last, before)) = items.split_last() else {
            unreachable!("ICE: a comma operator has operands");
        };
        let mut stmts = vec![];
        for e in before {
            let h = self.expr_stmt(e);
            Self::push(&mut stmts, S::Expr(h), e.span);
        }
        let value = self.expr(last, exp, want);
        let ty = value.ty;
        let block = hir::Block {
            stmts,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }
}
