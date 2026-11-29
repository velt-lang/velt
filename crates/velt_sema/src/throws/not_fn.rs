//! Node's `TypeError` for a call through `any` that holds no function (`o.ob()` with `o.ob`
//! a number), made in an async function outside every `catch` of it: the error rejects the
//! function's promise, as in Node, which an `await` in a `try` catches (velt_vir any_not_fn.rs
//! throws it to the function's own error). So does one in an arrow passed to a promise's
//! `then`, `catch` or `finally`: it rejects the promise the call returns.
//!
//! Such a function counts the error among what it throws ([`FnCx::note_any_call`] records the
//! source), except one whose `throws` clause is written without a `TypeError`: there velt_vir
//! stops the program with the message, as before. The error then travels as any other: through
//! the calls and awaits of the function, the promises and function values it flows into, to
//! written clauses and bounds that may not allow it and to `catch` variables whose use may not.
//! So a check that counted it and has errors is checked again from the start without it
//! ([`Ctx::without_not_fn`]): every such call stops the program, as before, and a program that
//! compiled before still compiles. A sync function keeps stopping at the call: its errors
//! would reach clauses through every caller (#3967).
//!
//! [`FnCx::note_any_call`]: crate::body::FnCx

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId, TyKind};
use crate::throws::FnTypeSeeds;

/// The source a call through `any` records: the prelude's `TypeError` (`None` without one).
/// Its span is [`Span::DUMMY`], which tells it apart from a `throw` of a `TypeError`.
pub(crate) fn not_fn_src(cx: &mut Ctx) -> Option<ThrowSrc> {
    let te = type_error(cx)?;
    Some(ThrowSrc::Direct(te, Span::DUMMY))
}

/// The prelude's `TypeError` type.
fn type_error(cx: &mut Ctx) -> Option<TyId> {
    let d = cx.prelude_adt("TypeError")?;
    Some(cx.ty.intern(TyKind::Adt(d, vec![])))
}

/// Is `s` the source [`not_fn_src`] made?
pub(super) fn is_not_fn(cx: &Ctx, s: &ThrowSrc) -> bool {
    let ThrowSrc::Direct(t, span) = s else {
        return false;
    };
    *span == Span::DUMMY
        && matches!(cx.ty.kind(*t), TyKind::Adt(d, args)
            if args.is_empty() && Some(*d) == cx.prelude_adt("TypeError"))
}

impl Ctx<'_> {
    /// Does a call through `any` in a function whose written error type is `clause` count the
    /// `TypeError` (module docs)? Not after a check that counted it had errors, nor where
    /// the clause leaves it out.
    pub(crate) fn not_fn_counts(&mut self, clause: Option<Option<TyId>>) -> bool {
        if self.fn_sites.seeds.not_fn_off {
            return false;
        }
        if let Some(allowed) = clause {
            let Some(te) = type_error(self) else {
                return false;
            };
            if self.error_outside(allowed, Some(te)).is_some() {
                return false;
            }
        }
        self.fn_sites.not_fn_srcs = true;
        true
    }

    /// The seeds of the check that starts over after this one, whose errors or dropped reports a
    /// check without what it counted may not have: without the `TypeError` of calls through
    /// `any`, then without the errors calls through `any` add.
    pub(crate) fn starts_over(&self) -> Option<FnTypeSeeds> {
        (self.without_not_fn()).or_else(|| self.without_any_calls())
    }

    /// The seeds to check the program with again when this check counted the `TypeError` of a
    /// call through `any` and has errors: the program may compile without it (module docs).
    /// What the checks so far found may rest on it (the sets of function types it was stored
    /// into, that the program holds a function that throws), so the next check starts over.
    pub(super) fn without_not_fn(&self) -> Option<FnTypeSeeds> {
        let sites = &self.fn_sites;
        if !sites.not_fn_srcs || sites.seeds.not_fn_off {
            return None;
        }
        if crate::error_count(self) == 0 {
            return None;
        }
        Some(sites.seeds.starting_over(true))
    }

    /// Does function `d` (with the members of its dispatch group, which share its error type)
    /// throw anything besides the `TypeError` of its calls through `any`, by its own sources?
    /// A function whose error type is written throws what its clause says.
    pub(super) fn throws_beyond_not_fn(&mut self, d: DefId, members: &[DefId]) -> bool {
        let one = [d];
        let members = if members.is_empty() {
            &one[..]
        } else {
            members
        };
        for &m in members {
            let Some(f) = self.try_fn(m) else {
                return true;
            };
            let written = f.declared_throws.is_some_and(|t| !t.from_body) || f.source.is_none();
            let srcs = f.throw_srcs.clone();
            if written {
                let t = self.fn_throws(m);
                if self.canon_error(t).is_some() {
                    return true;
                }
                continue;
            }
            for s in &srcs {
                if !is_not_fn(self, s) && super::infer::src_final(self, s).is_some() {
                    return true;
                }
            }
        }
        false
    }
}
