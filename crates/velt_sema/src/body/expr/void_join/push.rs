//! Arrows giving `push`'s new length (`(s) => log.push(s)`) beside functions that disagree with
//! them. Before `push` gave the length such an arrow gave nothing, and joined as one: code holding
//! one that doesn't check now, or whose join now splits into a union, is checked as then.

use velt_syntax::ast;
use velt_syntax::visit::{walk_expr, walk_stmt, Visit};

use super::shapes::{is_push, returned_values};
use crate::body::recheck::Mark;
use crate::body::{FnCx, MainJoins};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Does the type `t` of a join split what joined before `push` gave its length: a union of
    /// values that are not all functions (`((s) => f64)[] | ((s) => void)[]`, which can't be
    /// indexed), as itself or as the elements of an array or a tuple?
    pub(super) fn split_join(&mut self, t: TyId) -> bool {
        if let Some(ms) = self.cx.union_members(t) {
            return !(ms.iter()).all(|m| matches!(self.cx.ty.kind(*m), TyKind::FnPtr { .. }));
        }
        if let Some(e) = self.cx.ty.array_elem(t) {
            return self.split_join(e);
        }
        match self.cx.ty.kind(t).clone() {
            TyKind::Tuple(ts) => ts.into_iter().any(|x| self.split_join(x)),
            _ => false,
        }
    }

    /// [`Self::untyped_global_init`] of a module constant's initializer `e`: one holding an arrow
    /// giving `push`'s new length as before it gave the length, where only that checks.
    pub(crate) fn untyped_global_init_pushed(&mut self, e: &ast::Expr, mutable: bool) -> hir::Expr {
        let holds = expr_holds_push(e);
        self.push_checked(holds, |f| f.untyped_global_init(e, mutable))
    }

    /// `check` of code holding an arrow giving `push`'s new length (`holds`): where that reports
    /// an error, and checks with `push` giving nothing, as before it gave the length (and before
    /// joins were marked), it is checked that way instead.
    pub(crate) fn push_checked<T>(
        &mut self,
        holds: bool,
        mut check: impl FnMut(&mut Self) -> T,
    ) -> T {
        if !holds || self.main_joins != MainJoins::Off || self.push_retry {
            return check(self);
        }
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let (diags, temps) = (self.cx.diags.len(), self.call_temps.len());
        let outer = std::mem::replace(&mut self.push_retry, true);
        let first = check(self);
        self.push_retry = outer;
        if !self.cx.diags[diags..].iter().any(|d| d.is_error()) {
            return first;
        }
        drop(first);
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        let outer = std::mem::replace(&mut self.main_joins, MainJoins::Void);
        let void = self
            .trial_with(|lw| {
                check(lw);
                lw.cx.ty.unit
            })
            .is_some();
        if !void {
            self.main_joins = outer;
            return check(self);
        }
        let r = check(self);
        self.main_joins = outer;
        r
    }
}

/// Is `e` an arrow giving the new length of a `push` call, told by its name?
pub(super) fn is_push_arrow(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Arrow {
            ret: None,
            body: ast::ArrowBody::Expr(b),
            ..
        } => is_push(b),
        ast::ExprKind::Arrow {
            ret: None,
            body: ast::ArrowBody::Block(b),
            ..
        } => {
            let mut vs = vec![];
            returned_values(b, &mut vs);
            vs.into_iter().any(is_push)
        }
        _ => false,
    }
}

/// Finds an arrow giving `push`'s new length.
struct FindPush(bool);

impl<'a> Visit<'a> for FindPush {
    fn expr(&mut self, e: &'a ast::Expr) {
        self.0 |= is_push_arrow(e);
    }
}

/// Does the statement `s` hold an arrow giving `push`'s new length?
pub(crate) fn stmt_holds_push(s: &ast::Stmt) -> bool {
    let mut f = FindPush(false);
    walk_stmt(s, &mut f);
    f.0
}

/// Does the expression `e` hold an arrow giving `push`'s new length?
fn expr_holds_push(e: &ast::Expr) -> bool {
    let mut f = FindPush(false);
    walk_expr(e, &mut f);
    f.0
}
