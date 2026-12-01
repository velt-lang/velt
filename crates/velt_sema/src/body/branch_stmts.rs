//! Branches and the comma operator as statements: `if`, and a `?:`, `&&`, `||` or `??` whose value
//! is dropped (`c && f();`),
//! which is an `if` whose branches are expression statements: they need no common type, and what
//! they give (`c ? xs.push(1) : log()`) is dropped as a statement's value is.

use velt_common::Span;
use velt_syntax::ast;

use super::narrow::Fact;
use super::{FnCx, Want};
use crate::hir::{self, ExprKind as H, StmtKind as S};

/// A branch of an `if`.
enum Branch<'e> {
    Block(&'e ast::Block),
    Stmt(&'e ast::Stmt),
    /// An expression whose value is dropped (`FnCx::dropped`).
    Expr(&'e ast::Expr, bool),
    /// No `then` branch: the body is the `else` of `a || b;`.
    None,
}

impl FnCx<'_, '_> {
    pub(super) fn if_stmt(
        &mut self,
        cond: &ast::Expr,
        then: &ast::Block,
        els: Option<&ast::Stmt>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let els = els.map_or(Branch::None, Branch::Stmt);
        self.branches(cond, Branch::Block(then), els, span, out);
    }

    /// `e`, a `?:`, `&&`, `||` or `??` whose value is dropped (by `void e`: `void`).
    pub(super) fn dropped_branches(&mut self, e: &ast::Expr, void: bool) -> hir::Expr {
        let is_nothing;
        let (cond, then, els) = match &e.kind {
            ast::ExprKind::Cond { cond, then, els } => {
                (cond, Branch::Expr(then, void), Branch::Expr(els, void))
            }
            ast::ExprKind::Binary { op, lhs, rhs } => match op {
                ast::BinaryOp::And => (lhs, Branch::Expr(rhs, void), Branch::None),
                ast::BinaryOp::Nullish => {
                    is_nothing = Box::new(nothing_test(lhs));
                    (&is_nothing, Branch::Expr(rhs, void), Branch::None)
                }
                _ => (lhs, Branch::None, Branch::Expr(rhs, void)),
            },
            _ => unreachable!("ICE: a dropped branch is a `?:`, `&&`, `||` or `??`"),
        };
        let mut stmts = vec![];
        self.branches(cond, then, els, e.span, &mut stmts);
        let block = hir::Block {
            stmts,
            value: None,
            span: e.span,
        };
        let ty = match crate::flow::block_diverges(&block, &self.cx.ty) {
            true => self.cx.ty.never,
            false => self.cx.ty.unit,
        };
        self.mk(H::Block(block), ty, e.span)
    }

    /// `a, b, …` whose value is dropped: each operand is.
    pub(super) fn dropped_comma(
        &mut self,
        items: &[ast::Expr],
        void: bool,
        span: Span,
    ) -> hir::Expr {
        let (mut stmts, mut ty) = (vec![], self.cx.ty.unit);
        for e in items {
            let h = self.dropped(e, void);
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
    pub(super) fn comma(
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
            let h = self.dropped(e, false);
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

    /// Branch `b`, checked where `narrow` holds, and the facts that hold at its end; no block
    /// for no branch, where the facts hold as it is skipped.
    fn branch(&mut self, b: Branch<'_>, narrow: Vec<Fact>) -> (Option<hir::Block>, Vec<Fact>) {
        let (block, facts) = match b {
            Branch::Block(b) => self.block_narrowed_ending(b, &narrow),
            Branch::Stmt(s) => self.stmt_as_block_ending(s, &narrow),
            Branch::Expr(e, void) => self.narrowed_ending(e.span, &narrow, |s, out| {
                // `c ? null : f()`: a `null` dropped there does nothing (it has no type of its
                // own to check it as).
                if super::narrow::nothing_word(e) == Some("null") {
                    return;
                }
                let h = s.dropped(e, void);
                Self::push(out, S::Expr(h), e.span);
            }),
            Branch::None => return (None, narrow),
        };
        (Some(block), facts)
    }

    fn branches(
        &mut self,
        cond: &ast::Expr,
        then: Branch<'_>,
        els: Branch<'_>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let (when_true, when_false) = self.narrowing(cond);
        let c = self.cond(cond);
        let c = self.primitive_guard(cond, c);
        let exhausted_before = self.exhausted_union_local();
        let before = self.narrow_state();
        let super_before = (self.f.super_called, self.f.before_super);
        // Each branch starts from the state before the `if` with the condition's facts assumed,
        // and ends with what still holds there: a branch's own assignments win over the facts it
        // started from (#1226). Those end states are joined below.
        // `if (Sha.isSupported())`, `if (typeIs<A, B>())`: what the `then` branch may call.
        let guards = self.enter_guards(&c);
        let unmarked = self.instanceof_unmark(cond);
        let (t, then_facts) = self.branch(then, when_true);
        self.restore_marks(unmarked);
        self.exit_guards(guards);
        then_facts.iter().for_each(|f| self.narrow(f));
        let after_then = self.narrow_state();
        self.restore_narrowing(&before);
        // Each branch starts from the state before the `if`: `super(...)` once in each.
        let super_then = (self.f.super_called, self.f.before_super);
        (self.f.super_called, self.f.before_super) = super_before;
        let (e, els_facts) = self.branch(els, when_false);
        els_facts.iter().for_each(|f| self.narrow(f));
        self.f.super_called |= super_then.0;
        self.f.before_super &= super_then.1;
        let t = t.unwrap_or(hir::Block {
            stmts: vec![],
            value: None,
            span,
        });
        let then_div = crate::flow::block_diverges(&t, &self.cx.ty);
        let els_div = e
            .as_ref()
            .is_some_and(|b| crate::flow::block_diverges(b, &self.cx.ty));
        // Only the branches that fall through decide what still holds after the `if`
        // (`if (x == null) return;` narrows `x` for the rest of the block).
        match (then_div, els_div) {
            (false, false) => self.meet_narrowing(&after_then),
            (false, true) => self.restore_narrowing(&after_then),
            _ => {}
        }
        Self::push(
            out,
            S::If {
                cond: c,
                then: t,
                els: e,
            },
            span,
        );
        if !exhausted_before && self.exhausted_union_local() {
            // Every member of a union local was handled by a branch that left: the rest of
            // the block is unreachable (an `instanceof` / `typeof` chain is exhaustive).
            let msg = self.str_lit("unreachable: every union member was handled", span);
            let never = self.cx.ty.never;
            let p = self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
            Self::push(out, S::Expr(p), span);
        }
    }
}

/// `x == null`, the test of `x ?? …`.
fn nothing_test(x: &ast::Expr) -> ast::Expr {
    let expr = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span: x.span,
    };
    expr(ast::ExprKind::Binary {
        op: ast::BinaryOp::Eq,
        lhs: Box::new(x.clone()),
        rhs: Box::new(expr(ast::ExprKind::Lit(ast::Lit::Null))),
    })
}
