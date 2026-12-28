//! The warning for a generator whose errors end the program: one that may throw what a function
//! called through `any` does, given to an iterable type that names no error (`AsyncIterable<T>`;
//! `body/expr/generator_widen.rs`). Node throws such an error where the values are read. Not where
//! the only error is a promise's that the values can't hold (`items<number>(xs)` of a generic
//! generator, `body/expr/param_promise.rs`), nor in a program without a `catch` of its own, which
//! ends in Node too.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{self, Callee, DefId, ExprKind, TyId};

/// A generator given to an iterable type that takes none of its errors.
#[derive(Clone)]
pub(crate) struct AnyEnding {
    at: Span,
    /// The type of its values.
    elem: TyId,
    /// The generator function, where the generator is a call of one.
    made_by: Option<DefId>,
    /// The iterable type.
    to: TyId,
}

impl Ctx<'_> {
    /// Generator `h` of values of type `elem` is given to the iterable type `to` (module docs).
    pub(crate) fn note_any_ending(&mut self, h: &hir::Expr, elem: TyId, to: TyId) {
        let made_by = match &h.kind {
            ExprKind::Call {
                callee: Callee::Def(d, _),
                ..
            } => Some(*d),
            _ => None,
        };
        self.any_endings.push(AnyEnding {
            at: h.span,
            elem,
            made_by,
            to,
        });
    }

    /// The warning for the first of them in the program's own code that an error may reach.
    pub(crate) fn ending_warning(&mut self) -> Option<Diagnostic> {
        if self.own_catches.is_empty() {
            return None;
        }
        let mut endings = std::mem::take(&mut self.any_endings);
        endings.sort_by_key(|e| (e.at.file, e.at.lo));
        let e = endings.into_iter().find(|e| {
            let own = self.modules.iter().find(|m| m.file == e.at.file);
            own.is_some_and(|m| !m.is_std && !m.is_dependency()) && self.may_end(e)
        })?;
        let to = self.display(e.to);
        Some(
            Diagnostic::warning("what this generator throws ends the program here", e.at)
                .with_note(format!(
                    "a function it calls through `any`, or a promise it yields, may throw anything, and `{to}` names no error. Node throws it where the values are read"
                ))
                .with_note("take the generator as a `Generator<T>` or an `AsyncGenerator<T>`: its errors are thrown where it is read"),
        )
    }

    /// Is `h` a call of a function whose errors are, so far, those of calls through `any`, counted
    /// as throwing while bodies are checked (`AnyNow::live`)? Its own, or those of functions it
    /// calls by name, as the `Proxy` method such a call may run.
    pub(crate) fn throws_only_any_calls(&mut self, h: &hir::Expr) -> bool {
        let ExprKind::Call {
            callee: Callee::Def(d, _),
            ..
        } = &h.kind
        else {
            return false;
        };
        if !self.fn_sites.any_now.live {
            return false;
        }
        let (mut todo, mut seen) = (vec![*d], FxHashSet::default());
        let (mut any_call, mut other) = (false, vec![]);
        while let Some(d) = todo.pop() {
            if !seen.insert(d) {
                continue;
            }
            crate::body::recheck::asks_throws(self, d);
            let is_std = self.scopes[self.fn_info(d).module].is_std;
            for s in &self.fn_info(d).throw_srcs {
                match s {
                    // What a proxy's traps throw, not known yet, is no compile error either.
                    ThrowSrc::Direct(t, _) if is_std && self.err_var(*t).is_some() => {}
                    ThrowSrc::AnyCall(_) => any_call = true,
                    // One with a `throws` of its own throws that, whatever its body does.
                    ThrowSrc::Call(g, ..) if self.fn_info(*g).declared_throws.is_none() => {
                        todo.push(*g)
                    }
                    s => other.push(s.clone()),
                }
            }
        }
        let thrown = super::srcs_now(self, &other).map(|t| self.solved_type(t));
        let never = self.ty.never;
        any_call && self.error_outside(Some(never), thrown).is_none()
    }

    /// May the generator of `e` throw at all: do its values hold a promise, or does its function
    /// throw more than the error of a promise held there?
    fn may_end(&mut self, e: &AnyEnding) -> bool {
        if self.dynamic(e.elem).is_some() || self.holds_promise(e.elem) {
            return true;
        }
        let Some(d) = e.made_by else {
            return false;
        };
        let held = &self.held_errors;
        let more: Vec<ThrowSrc> = (self.fn_info(d).throw_srcs.iter())
            .filter(|s| !matches!(s, ThrowSrc::AnyCall(at) if held.contains(at)))
            .cloned()
            .collect();
        // A loop over an iterable that throws nothing is a source without an error.
        let thrown = super::srcs_now(self, &more).map(|t| self.solved_type(t));
        let never = self.ty.never;
        self.error_outside(Some(never), thrown).is_some()
    }
}
