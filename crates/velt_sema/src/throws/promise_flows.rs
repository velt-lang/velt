//! What promises reject with, carried through the program in one check (#5671).
//!
//! A `Promise<T>` written without an error type takes the errors of the promises stored there
//! (`promise_sites`), and its type holds them from the next check on. With the types alone, an
//! error moved one step per check: from a field to the async function that awaits it, from that
//! function to the field its promise is stored in, and so on; a chain of `n` such steps took
//! `2n` checks. So the inference of one check follows both steps itself:
//! - an `await` of a promise read from a site throws what is stored there so far
//!   (`ThrowSrc::Indirect` with the site), beside what its type says;
//! - the promise of an async function's call stored into a site brings the errors the function
//!   is found to throw ([`Ctx::seed_async_stores`]).
//!
//! Only where the site is known, as for the stores themselves. The next check has the errors in
//! the types, where both add nothing.

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{Callee, Expr, ExprKind as H, TyId, TyKind};
use velt_common::Span;

impl FnCx<'_, '_> {
    /// An `any` goes where errors are inferred: `reject(e)` with one, or a promise that rejects with
    /// one stored into a `Promise<T>` written without an error type. Both convert to the errors
    /// known there so far (a `TypeError` an executor's `catch` found), so no mismatch asks for the
    /// next check with the `any` (`report_mismatch`): the site takes it here.
    pub(crate) fn seed_any_rejection(&mut self, h: &Expr, exp: TyId) {
        if h.ty == exp || self.cx.scopes[self.module].is_std {
            return;
        }
        let any = self.cx.any_type();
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

    /// `h`, a promise, is awaited: it throws what is stored where it is read from.
    pub(crate) fn await_site(&mut self, h: &Expr) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        if let Some(site) = self.site_of_value(h) {
            self.throw_src(ThrowSrc::Indirect(h.ty, Some(site), h.span));
        }
    }

    /// `h`, stored into `site`, may be the promise of an async function's call.
    pub(crate) fn note_async_store(&mut self, h: &Expr, site: Span) {
        let mut h = h;
        while let H::Upcast(x) | H::Cast(x) = &h.kind {
            h = x;
        }
        let H::Call {
            callee: Callee::Def(d, targs),
            ..
        } = &h.kind
        else {
            return;
        };
        if self.is_async_fn(*d) {
            let store = (*d, targs.clone(), site);
            self.cx.fn_sites.async_stores.push(store);
        }
    }
}

impl Ctx<'_> {
    /// Adds what the async functions are found to throw so far to the sites their promises are
    /// stored into. True when a site's set grew.
    pub(super) fn seed_async_stores(&mut self) -> bool {
        if self.fn_sites.program_has_vars() || self.fn_sites.is_last() {
            return false;
        }
        self.bring_async_stores()
    }

    /// [`Self::seed_async_stores`] in any check. One with error-set variables does it once they
    /// are solved and their sets are written into the next check's (`Ctx::var_seeds`), which
    /// would find these errors itself only at its end, and take another check for them.
    pub(super) fn bring_async_stores(&mut self) -> bool {
        let before = self.fn_sites.added;
        let stores = std::mem::take(&mut self.fn_sites.async_stores);
        for (d, targs, site) in &stores {
            let Some(e) = self.fn_throws(*d) else {
                continue;
            };
            let e = self.subst(e, targs);
            let e = self.solved_type(e);
            let members = self.error_members(e);
            let ported: Option<Vec<_>> = members.into_iter().map(|m| self.port_thrown(m)).collect();
            if let Some(ported) = ported {
                self.add_to_site(*site, &ported);
            }
        }
        self.fn_sites.async_stores = stores;
        self.fn_sites.added > before
    }
}
