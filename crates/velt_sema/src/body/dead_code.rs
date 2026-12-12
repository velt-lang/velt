//! Code under a condition that is `false` while compiling: the right side of `false && e` and
//! `true || e`, the other branch of `false ? a : b`, `if (false) { … }`. A package's `define`
//! makes such conditions (`__DEV__: "false"` turns `if (__DEV__ && …)` into `if (false && …)`,
//! velt_loader ambient.rs), and the code behind them never runs.
//!
//! It is still checked: a type error there is reported, as `tsc` reports it. What is not
//! reported is what Velt refuses only because it couldn't compile the operation (a "cannot
//! tell" of `"k" in o`): the code is never run, so its value there is any value of its type.
//! [`FnCx::dead`] counts the dead conditions the code being checked is under.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E};

use crate::body::FnCx;
use crate::hir;

/// The value of condition `e` while compiling, if it has one: a boolean literal, in
/// parentheses, negated, or joined with `&&` / `||` where that decides it (`false && e` is
/// `false` whatever `e` is).
pub(crate) fn const_bool(e: &ast::Expr) -> Option<bool> {
    match &e.kind {
        E::Lit(ast::Lit::Bool(b)) => Some(*b),
        E::Paren(inner) => const_bool(inner),
        E::Unary {
            op: ast::UnaryOp::Not,
            expr,
        } => const_bool(expr).map(|b| !b),
        E::Binary {
            op: B::And,
            lhs,
            rhs,
        } => match const_bool(lhs)? {
            false => Some(false),
            true => const_bool(rhs),
        },
        E::Binary {
            op: B::Or,
            lhs,
            rhs,
        } => match const_bool(lhs)? {
            true => Some(true),
            false => const_bool(rhs),
        },
        _ => None,
    }
}

impl FnCx<'_, '_> {
    /// Is the code being checked under a condition that is `false` while compiling?
    pub(crate) fn in_dead_code(&self) -> bool {
        self.dead > 0
    }

    /// `f`, checked as dead code when `dead` (module docs).
    pub(crate) fn dead_if<R>(&mut self, dead: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        self.dead += dead as u32;
        let r = f(self);
        self.dead -= dead as u32;
        r
    }

    /// The boolean `b`, a value dead code gives in place of what it couldn't compile.
    pub(crate) fn bool_lit_at(&self, b: bool, span: Span) -> hir::Expr {
        self.mk(
            hir::ExprKind::Lit(hir::Lit::Bool(b)),
            self.cx.ty.bool_,
            span,
        )
    }
}
