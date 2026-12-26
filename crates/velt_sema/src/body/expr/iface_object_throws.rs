//! What a conditional function value filling an interface literal's method throws
//! (`iface_object.rs`).

use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// What a conditional function value (`c ? f : g`) throws, and what the promise it gives
    /// rejects with: the errors of either branch, each checked against `exp` in a trial. Its branches are then checked against the
    /// function type throwing them all, which each converts to where it is made. `None` for
    /// any other value, or a branch that is no function.
    pub(super) fn branches_throw(&mut self, e: &ast::Expr, exp: TyId) -> Option<(TyId, TyId)> {
        let mut e = e;
        while let ast::ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let ast::ExprKind::Cond { then, els, .. } = &e.kind else {
            return None;
        };
        let never = self.cx.ty.never;
        let (mut throws, mut rejects) = (None, None);
        for b in [then, els] {
            let (t, r) = match self.branches_throw(b, exp) {
                Some(both) => both,
                None => self.trial_throws(b, exp)?,
            };
            throws = self.cx.join_errors(throws, (t != never).then_some(t));
            rejects = self.cx.join_errors(rejects, (r != never).then_some(r));
        }
        Some((throws.unwrap_or(never), rejects.unwrap_or(never)))
    }

    /// What function value `e` throws and its promise rejects with, checked against `exp` and
    /// rolled back.
    fn trial_throws(&mut self, e: &ast::Expr, exp: TyId) -> Option<(TyId, TyId)> {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let h = self.expr(e, Some(exp), Want::Move);
        let ok = !mark.own_failed(self.cx);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        let t = self.fn_throws(h.ty).filter(|_| ok)?;
        let r = match self.fn_ret(h.ty).map(|r| self.cx.ty.kind(r)) {
            Some(&TyKind::Promise(_, e)) => e,
            _ => self.cx.ty.never,
        };
        (!self.cx.ty.has_error(t) && !self.cx.ty.has_error(r)).then_some((t, r))
    }
}
