//! `(x as Sub).field`, `(x as Sub).method()` and `f(x as Sub)` of a variable `x` of a base class, where
//! `f` only borrows it: the object is read where `x` holds it.
//!
//! Sema makes `x instanceof Sub ? x : panic` of the cast (`body/expr/downcast.rs`), a value that
//! owns what it holds: the object would be counted up for it and down again once it was used. A
//! variable that is never assigned, moved or captured keeps its object as long as the use needs it,
//! so the test alone is left.

use velt_sema::hir::{self, ExprKind as K, LocalId, PatKind as P, UseMode};

use crate::lower::{stabilize, FnLower};
use crate::vir::Operand;

impl FnLower<'_, '_> {
    /// The object of the cast `e` where its variable holds it, once the test passed; `None` (nothing
    /// lowered) for any other expression.
    pub(in crate::lower) fn lent_cast(&mut self, e: &hir::Expr) -> Option<Operand> {
        let K::If { cond, then, els } = &e.kind else {
            return None;
        };
        let K::Downcast(value) = &then.kind else {
            return None;
        };
        let value = stabilize::shared_place(value).unwrap_or(value);
        let K::Local(l, mode) = value.kind else {
            return None;
        };
        if mode == UseMode::Move || !tests(cond, l) || !is_cast_failure(els) {
            return None;
        }
        let (from, to) = (self.sub(value.ty), self.sub(e.ty));
        let classes = self.cx.is_class(from) && self.cx.is_class(to);
        if !classes
            || self.cx.proxiable(to)
            || self.cx.proxiable(from)
            || self.cx.lock_counted(from)
            || self.asyncx.is_some()
            || self.frozen_root(value)
            || !self.holds_to_the_end(l)
        {
            return None;
        }
        let test = self.expr(cond);
        let (ok, fail) = (self.new_block(), self.new_block());
        self.branch(test, ok, fail);
        self.switch_to(fail);
        self.expr_stmt(els);
        self.switch_to(ok);
        let read = hir::Expr {
            kind: K::Local(l, UseMode::Borrow),
            ty: value.ty,
            span: value.span,
        };
        Some(self.expr(&read))
    }
}

/// Is `cond` `x instanceof C` of the variable `l`?
fn tests(cond: &hir::Expr, l: LocalId) -> bool {
    let K::Match { scrutinee, arms } = &cond.kind else {
        return false;
    };
    let [yes, no] = arms.as_slice() else {
        return false;
    };
    matches!(scrutinee.kind, K::Local(x, UseMode::Borrow) if x == l)
        && matches!(yes.pat.kind, P::InstanceOf(_))
        && matches!(no.pat.kind, P::Wildcard)
        && yes.guard.is_none()
        && no.guard.is_none()
        && matches!(yes.body.kind, K::Lit(hir::Lit::Bool(true)))
        && matches!(no.body.kind, K::Lit(hir::Lit::Bool(false)))
}

/// Is `e` the error of a cast that fails?
fn is_cast_failure(e: &hir::Expr) -> bool {
    matches!(&e.kind, K::Call { callee: hir::Callee::Intrinsic(hir::Intrinsic::Panic), args }
        if hir::panic_type_error(args, true).is_some())
}
