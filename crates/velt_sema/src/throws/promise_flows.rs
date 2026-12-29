//! Rejections with an `any`, stored where a promise's errors are inferred (#5671).

use crate::body::FnCx;
use crate::hir::{Expr, TyId, TyKind};

impl FnCx<'_, '_> {
    /// An `any` goes where errors are inferred: `reject(e)` with one, or a promise that rejects with
    /// one stored into a `Promise<T>` written without an error type. Both convert to the errors
    /// known there so far (a `TypeError` an executor's `catch` found), so no mismatch asks for the
    /// next check with the `any` (`report_mismatch`): the site takes it here.
    pub(crate) fn seed_any_rejection(&mut self, h: &Expr, exp: TyId) {
        if h.ty == exp || self.cx.scopes[self.module].is_std {
            return;
        }
        let any = self.cx.any_error();
        let promise = match (self.cx.ty.kind(h.ty), self.cx.ty.kind(exp)) {
            (&TyKind::Promise(v, e), &TyKind::Promise(w, f)) => {
                v == w && e != f && any == Some(e) && !self.cx.is_err_var(f)
            }
            _ => false,
        };
        // Into an error-set variable it goes as any error does (`store_into_promise_var`).
        let rejects = !self.cx.fn_sites.rejects.is_empty() && any == Some(h.ty);
        if promise {
            (self.cx).storing_at(h.span, |cx| cx.seed_promise_site(h.ty, exp));
        } else if rejects && !self.cx.is_err_var(exp) {
            (self.cx).storing_at(h.span, |cx| cx.seed_reject(h.ty, exp));
        }
    }
}
