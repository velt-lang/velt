//! The `catch` of a `try` whose calls through `any` throw `any` (`throws::any_calls`, #3980). Its
//! variable's type holds the `any` (`Ctx::any_calls_now`), so its body may not check where it
//! did before: a member of the class the `try` throws, read through what is now an `any`, has
//! no type to narrow, map or switch on. Such a `catch` keeps the type it had before, what its
//! `try` throws without the calls through `any`: the `any` is caught as an object of a class
//! that type holds, and any other value is reported as uncaught where it is thrown, as before
//! (velt_vir `route_error`, `any_error_into`). The program goes on with the flag; only that
//! `catch` takes the calls' errors as before. The body is checked as a trial with the `any`
//! first; a body that checks without a diagnostic takes it.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::ThrowSrc;

impl FnCx<'_, '_> {
    /// The throw sources the type of the `catch` (`pat`, `blk`) of a `try` that throws `srcs`
    /// is made of: `srcs`, or, where a body that uses the variable reports with the calls
    /// through `any` in it, `srcs` without them (module docs).
    pub(crate) fn any_call_catch_srcs(
        &mut self,
        srcs: &[ThrowSrc],
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        span: Span,
    ) -> Vec<ThrowSrc> {
        let calls = |s: &ThrowSrc| matches!(s, ThrowSrc::AnyCall(_));
        let name = match pat.map(|p| &p.kind) {
            Some(ast::PatternKind::Ident(n)) => n.name.as_str(),
            _ => return srcs.to_vec(),
        };
        if !srcs.iter().any(calls) || !super::catch_any::used(blk, name) {
            return srcs.to_vec();
        }
        let without: Vec<ThrowSrc> = srcs.iter().filter(|s| !calls(s)).cloned().collect();
        let with = crate::throws::srcs_now(self.cx, srcs);
        if with == crate::throws::srcs_now(self.cx, &without) {
            return srcs.to_vec();
        }
        let ety = with.map_or(self.cx.ty.never, |t| {
            self.cx.assume_vars_known(Some(t)).unwrap_or(t)
        });
        let key = (
            blk.span,
            ety,
            self.named_local_types(&super::catch_any::wrap(blk)),
        );
        let fits = match self.any_catch_choices.get(&key) {
            Some(&fits) => fits,
            None => {
                let fits = self.handler_checks(srcs, pat, blk, ety, span);
                self.any_catch_choices.insert(key, fits);
                fits
            }
        };
        match fits {
            true => srcs.to_vec(),
            false => {
                crate::timings::mark("mark: any_calls catch kept as before");
                without
            }
        }
    }

    /// Does the `catch` body `blk` check without a diagnostic with a variable of type `ety`? A
    /// trial: what checking it added is undone.
    fn handler_checks(
        &mut self,
        srcs: &[ThrowSrc],
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        ety: crate::hir::TyId,
        span: Span,
    ) -> bool {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let temps = self.call_temps.len();
        self.handler(srcs.to_vec(), pat, blk, ety, span);
        let fits = !self.cx.diags.iter().skip(diags).any(|d| d.is_error());
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        fits
    }
}
