//! The warning for a `catch` that misses what functions called through `any` throw (#5629).
//!
//! A program whose calls through `any` throw is checked again without following their errors when
//! a check that follows them has an error ([`Ctx::without_any_calls`]), so that it compiles as
//! one that converts no throwing function. Its `catch` clauses then miss those errors, where
//! Node takes them. The check given up knows which would have taken one and what stood in the
//! way: the first of the program's own (not std's or a package's) is named, once.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId};

/// A `catch` that misses the errors of calls through `any`, and why.
pub(crate) struct MissedCatch {
    catch: Span,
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

    /// In a check about to be given up for following the errors of calls through `any`: the
    /// first `catch` of the program's own code that takes one, with what stood in the way.
    pub(crate) fn missed_catch(&mut self) -> Option<MissedCatch> {
        let (cause, stop) = self.any_calls_cause()?;
        let mut catches = std::mem::take(&mut self.own_catches);
        catches.sort_by_key(|c| (c.at.file, c.at.lo));
        // The functions found not to lead to `stop`, for all the `catch` clauses together.
        let mut seen = FxHashSet::default();
        let catch = catches.into_iter().find(|c| {
            c.takes_any || stop.is_some_and(|d| self.comes_from(&c.srcs, d, &mut seen))
        })?;
        Some(MissedCatch {
            catch: catch.at,
            cause,
        })
    }

    /// May what `srcs` throw come out of function `d`? `seen`: the functions known not to lead
    /// there, which this adds to.
    fn comes_from(&self, srcs: &[ThrowSrc], d: DefId, seen: &mut FxHashSet<DefId>) -> bool {
        let called = |srcs: &[ThrowSrc]| -> Vec<DefId> {
            let calls = srcs.iter().filter_map(|s| match s {
                ThrowSrc::Call(g, ..) => Some(*g),
                _ => None,
            });
            calls.collect()
        };
        let mut work = called(srcs);
        while let Some(g) = work.pop() {
            if g == d {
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

impl MissedCatch {
    /// The warning, for the program checked without following those errors.
    pub(crate) fn warning(&self) -> Diagnostic {
        let msg = "this `catch` misses what a function called through `any` throws";
        let d = Diagnostic::warning(msg, self.catch);
        let ends = "no `catch` of the program takes such an error: it ends the program as uncaught. Node catches it";
        match &self.cause {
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
