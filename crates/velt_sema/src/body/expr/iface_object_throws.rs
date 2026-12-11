//! What a conditional function value filling an interface literal's method throws
//! (`iface_object.rs`).

use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// What a conditional function value (`c ? f : g`) throws: the errors of either branch,
    /// each checked against `exp` in a trial. Its branches are then checked against the
    /// function type throwing them all, which each converts to where it is made. `None` for
    /// any other value, or a branch that is no function.
    pub(super) fn branches_throw(&mut self, e: &ast::Expr, exp: TyId) -> Option<TyId> {
        let mut e = e;
        while let ast::ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let ast::ExprKind::Cond { then, els, .. } = &e.kind else {
            return None;
        };
        let never = self.cx.ty.never;
        let mut acc = None;
        for b in [then, els] {
            let t = match self.branches_throw(b, exp) {
                Some(t) => t,
                None => self.trial_throws(b, exp)?,
            };
            acc = self.cx.join_errors(acc, (t != never).then_some(t));
        }
        Some(acc.unwrap_or(never))
    }

    /// What function value `e` throws, checked against `exp` and rolled back.
    fn trial_throws(&mut self, e: &ast::Expr, exp: TyId) -> Option<TyId> {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let h = self.expr(e, Some(exp), Want::Move);
        let ok = self.cx.diags.len() == diags;
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        let t = self.fn_throws(h.ty).filter(|_| ok)?;
        (!self.cx.ty.has_error(t)).then_some(t)
    }
}
