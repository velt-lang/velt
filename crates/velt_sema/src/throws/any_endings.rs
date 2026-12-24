//! The warning for a generator whose errors end the program: one that may throw what a function
//! called through `any` does, given to an iterable type that names no error (`AsyncIterable<T>`;
//! `body/expr/generator_widen.rs`). Node throws such an error where the values are read. Not where
//! the only error is a promise's that the values can't hold (`items<number>(xs)` of a generic
//! generator, `body/expr/param_promise.rs`), nor in a program without a `catch` of its own, which
//! ends in Node too.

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
