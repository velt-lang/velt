//! The `catch` of a `try` whose calls through `any` throw `any` (`throws::any_calls`, #3980). Its
//! variable's type holds the `any`, so its body may not check where it did before: a member of
//! the class the `try` throws, read through what is now an `any`, has no type to narrow, map or
//! switch on. A flagged check whose errors all lie in the bodies of such `catch`es
//! (`FnSites::any_catches`) starts over with the flag and those `catch`es keeping the type they
//! had before (`FnTypeSeeds::kept_catches`, `Ctx::without_any_calls`): what the `try` throws with
//! the calls through `any` counting as nothing. Such a `catch` takes the `any` as an object of a
//! class that type holds, and reports any other value as uncaught where it is thrown, as before
//! (velt_vir `route_error`, `any_error_into`). The rest of the program keeps the flag.

use velt_common::Span;

use crate::body::FnCx;
use crate::defs::ThrowSrc;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// The type of the variable of the `catch` at `span` (its `try` throwing `srcs`) when it
    /// keeps the type it had without the calls through `any` (module docs). The `catch` is
    /// recorded (`FnSites::kept_catches`), with the check of its type against the final
    /// inference.
    pub(crate) fn any_call_kept_catch(&mut self, srcs: &[ThrowSrc], span: Span) -> Option<TyId> {
        if !self.cx.fn_sites.seeds.kept_catches.contains(&span) {
            return None;
        }
        self.cx.fn_sites.any_now.without = true;
        let without = crate::throws::srcs_now(self.cx, srcs);
        self.cx.fn_sites.any_now.without = false;
        let without = self.cx.assume_vars_known(without);
        crate::timings::mark("mark: any_calls catch kept as before");
        self.cx.fn_sites.kept_catches.insert(span);
        self.cx.throw_checks.push(crate::throws::ThrowCheck {
            srcs: srcs.to_vec(),
            observed: without,
            exact: false,
            span,
        });
        Some(without.unwrap_or(self.cx.ty.never))
    }

    /// The `catch` at `span` with body `body` has a variable of type `ety`: when that holds the
    /// `any` of calls through `any`, it is recorded (`FnSites::any_catches`).
    pub(crate) fn note_any_catch(&mut self, ety: TyId, span: Span, body: Span) {
        let Some(any) = self.cx.any_type() else {
            return;
        };
        if !self.cx.fn_sites.any_calls || self.cx.scopes[self.module].is_std {
            return;
        }
        if ety == any || self.cx.error_members(ety).contains(&any) {
            self.cx.fn_sites.any_catches.push((span, body));
        }
    }
}
