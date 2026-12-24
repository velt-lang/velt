//! The warning for a `catch` that misses what functions called through `any` throw (#5629).
//!
//! A program whose calls through `any` throw is checked again where a check that follows their
//! errors has an error itself: with those calls off near the place in the way, else everywhere
//! ([`Ctx::without_any_calls`]), so that it compiles as one that converts no throwing function. A
//! `catch` around such a call then misses the error, where Node takes it. The check given up
//! knows what stood in the way, and the last one which calls are off: the first `catch` of the
//! program's own (not std's or a package's) that one of them is behind is named, once.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::defs::{FnKind, ThrowSrc};
use crate::hir::{DefId, TyId};

/// Why a check that followed the errors of calls through `any` was given up, and the first `catch`
/// of the program's own that takes one.
pub(crate) struct Missed {
    catch: Option<Span>,
    cause: Cause,
}

enum Cause {
    /// A function (its name and where) whose `throws` names a type an `any` can't be told from.
    Clause {
        name: String,
        at: Span,
        allowed: String,
    },
    /// The check that follows the errors reports this.
    Error { message: String, at: Span },
}

/// A `catch` clause of the program's own code.
#[derive(Clone)]
pub(crate) struct OwnCatch {
    at: Span,
    srcs: Vec<ThrowSrc>,
    /// The error of a call through `any` is among what it takes.
    takes_any: bool,
}

impl Ctx<'_> {
    /// Keeps `check` if it is a `catch` clause's in the program's own code, not std's or a
    /// package's, in a check that follows the errors of calls through `any`. `takes`: what the
    /// clause takes, as inference has it.
    pub(super) fn note_catch(&mut self, check: &super::ThrowCheck, takes: Option<TyId>) {
        let at = check.span;
        if at == Span::DUMMY || !self.catch_spans.contains(&at) || !self.any_calls_flagged() {
            return;
        }
        let module = self.modules.iter().find(|m| m.file == at.file);
        if module.is_none_or(|m| m.is_std || m.is_dependency) {
            return;
        }
        let any = self.any_type();
        let takes_any = takes
            .zip(any)
            .is_some_and(|(t, any)| t == any || self.error_members(t).contains(&any));
        self.own_catches.push(OwnCatch {
            at,
            srcs: check.srcs.clone(),
            takes_any,
        });
    }

    /// In a check about to be given up for following the errors of calls through `any`: what stood
    /// in the way, and the first `catch` of the program's own code that takes one.
    pub(crate) fn missed_catch(&mut self) -> Option<Missed> {
        let (cause, stop) = self.any_calls_cause()?;
        let stop: FxHashSet<DefId> = stop.into_iter().collect();
        let catch = self.first_catch(&stop, |c| c.takes_any);
        Some(Missed { catch, cause })
    }

    /// The warning for what `m` says of an earlier check, after the last one: for the `catch`
    /// found there when no call through `any` throws in the program, else for the first one behind
    /// a call that is off. `None` when no `catch` misses anything.
    pub(crate) fn still_missed(&mut self, m: Missed) -> Option<Diagnostic> {
        let seeds = &self.fn_sites.seeds;
        if seeds.any_calls_off {
            return m.catch.map(|c| m.cause.warning(c, true));
        }
        if seeds.any_calls_off_in.is_empty() {
            return None;
        }
        let (tries, fns) = (
            std::mem::take(&mut self.any_off_catches),
            std::mem::take(&mut self.any_off_fns),
        );
        let catch = self.first_catch(&fns, |c| tries.contains(&c.at))?;
        Some(m.cause.warning(catch, false))
    }

    /// The first `catch` of the program's own code that `own` says yes to, or that what one of the
    /// functions `behind` throws may reach.
    fn first_catch(
        &mut self,
        behind: &FxHashSet<DefId>,
        own: impl Fn(&OwnCatch) -> bool,
    ) -> Option<Span> {
        let mut catches = std::mem::take(&mut self.own_catches);
        catches.sort_by_key(|c| (c.at.file, c.at.lo));
        // The functions found not to lead there, for all the `catch` clauses together.
        let mut seen = FxHashSet::default();
        let found = (catches.into_iter())
            .find(|c| own(c) || !behind.is_empty() && self.comes_from(&c.srcs, behind, &mut seen));
        found.map(|c| c.at)
    }

    /// May what `srcs` throw come out of one of the functions `behind`? `seen`: the functions
    /// known not to lead there, which this adds to.
    fn comes_from(
        &self,
        srcs: &[ThrowSrc],
        behind: &FxHashSet<DefId>,
        seen: &mut FxHashSet<DefId>,
    ) -> bool {
        let called = |srcs: &[ThrowSrc]| -> Vec<DefId> {
            let calls = srcs.iter().filter_map(|s| match s {
                ThrowSrc::Call(g, ..) => Some(*g),
                _ => None,
            });
            calls.collect()
        };
        let mut work = called(srcs);
        while let Some(g) = work.pop() {
            if behind.contains(&g) {
                return true;
            }
            if seen.insert(g) {
                crate::check_work::add_missed_catch_step();
                work.extend(called(&self.fn_info(g).throw_srcs));
            }
        }
        false
    }

    /// Why this check is given up: its first error, or the function whose `throws` can't take an
    /// `any` ([`Ctx::any_call_report`]), with that function.
    fn any_calls_cause(&self) -> Option<(Cause, Option<DefId>)> {
        if let Some(d) = self.diags.iter().find(|d| d.is_error()) {
            let cause = Cause::Error {
                message: d.message.clone(),
                at: d.labels.first().map_or(Span::DUMMY, |l| l.span),
            };
            return Some((cause, None));
        }
        let (key, allowed): (Span, TyId) = self.any_calls_off_at?;
        let f = (self.unit_fns().into_iter()).find(|&d| self.fn_info(d).span == key)?;
        let info = self.fn_info(f);
        let cause = Cause::Clause {
            name: super::checks::short_name(&info.name),
            at: info.name_span,
            allowed: self.display(allowed),
        };
        Some((cause, Some(f)))
    }
}

impl FnCx<'_, '_> {
    /// A call being checked throws what a function called through `any` does, and such calls are
    /// off here (`any_calls_off_here`): noted for the `try` around it, else for the function.
    pub(crate) fn note_any_off(&mut self) {
        if self.f.catch_depth > 0 {
            self.f.any_off_seen = true;
        } else if let Some(d) = self.body_def.filter(|_| self.f.kind != FnKind::Closure) {
            self.cx.any_off_fns.insert(d);
        }
    }
}

impl Cause {
    /// The warning at `catch`. `everywhere`: no call through `any` of the program throws.
    fn warning(&self, catch: Span, everywhere: bool) -> Diagnostic {
        let msg = "this `catch` misses what a function called through `any` throws";
        let d = Diagnostic::warning(msg, catch);
        let ends = match everywhere {
            true => "no `catch` of the program takes such an error: it ends the program as uncaught. Node catches it",
            false => "such an error ends the program as uncaught here. Node catches it",
        };
        match self {
            Cause::Clause { name, at, allowed } => d
                .with_label(*at, format!("`{name}` may throw only `{allowed}`"))
                .with_note(ends)
                .with_note(format!(
                    "a call through `any` in `{name}` may throw anything, which can't be told from a `{allowed}`: catch the error inside `{name}`, or leave out its `throws`"
                )),
            Cause::Error { message, at } => d
                .with_label(*at, message.clone())
                .with_note(ends)
                .with_note("a check that follows such errors reports the error marked above, so they are left out: change that code so that it compiles with them (a caught value is an `any` then: `e as MyError`)"),
        }
    }
}
