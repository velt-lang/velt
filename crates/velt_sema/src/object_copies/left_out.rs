//! Object literals with a spread checked as the type of a value beside them, which has no room for
//! a field that only the spread gives (`body::expr::spread_lost`, #6115). The field is left out,
//! which is what costs less where nothing shows it: `const p = o ?? { a: 0, ...n }; p.a += 1`. Where
//! the program could tell (it prints, serializes, lists the keys of or converts to an `any` a value
//! that may hold the object, or tests it for that field), or doesn't compile, the check runs another
//! round (`crate::rounds`) in which the literal has a type of its own, and what holds both has their
//! union. A program that doesn't compile with that union is checked as before.

use velt_common::Span;

use super::{derived, Copy, Dynamic, Seen};
use crate::ctx::Ctx;
use crate::error_count;
use crate::hir::TyId;

/// What a round notes and is checked with.
#[derive(Clone, Default)]
pub(crate) struct LeftOut {
    /// The literals (or the conditional, field or array around them) whose type is their own.
    pub(super) apart: Apart,
    /// The literals that lost a field, as copies of the value of their own type: `Copy::span` is
    /// where the decision is made.
    pub(crate) made: Vec<Copy>,
    /// Of those, the places where the program could tell.
    pub(super) shown: Vec<Span>,
}

/// What the rounds before found.
#[derive(Clone, Default)]
pub(crate) struct Apart {
    pub(super) at: Vec<Span>,
    /// The program doesn't compile with them.
    pub(super) off: bool,
}

impl LeftOut {
    /// Has the literal at `span` (or what it is in) a type of its own?
    pub(crate) fn has_own(&self, span: Span) -> bool {
        let inside = |s: &Span| s.file == span.file && s.lo <= span.lo && span.hi <= s.hi;
        self.apart.at.iter().any(inside)
    }

    /// Notes that the literal of type `from`, checked as a `to` because of the decision at `span`,
    /// lost what `to` has no field for: it kept `fields`.
    pub(crate) fn note(&mut self, (from, to): (TyId, TyId), fields: Vec<String>, span: Span) {
        if self.apart.off {
            return;
        }
        self.made.push(Copy {
            from,
            to,
            fields,
            absent: vec![],
            span,
            source: None,
            fresh: true,
            in_order: false,
            generic: false,
            record: false,
            assign: false,
        });
    }

    pub(crate) fn is_off(&self) -> bool {
        self.apart.off
    }
}

/// Finds the literals in `left` whose lost field the program could see: it looks at a value that
/// may hold one, or an object one was spread into.
pub(super) fn find_shown(
    cx: &mut Ctx,
    left: &mut LeftOut,
    (seen, in_keys): (&[(TyId, Span, Seen)], &[String]),
    (spreads, looks): (&[derived::SpreadInto], &Dynamic),
) {
    if left.made.is_empty() {
        return;
    }
    let lost = derived::lost_of(cx, &left.made);
    let (into, _, over) = derived::derived_targets(cx, &left.made, &lost, spreads);
    for (i, c) in left.made.iter().enumerate() {
        if left.shown.contains(&c.span) {
            continue;
        }
        let targets: Vec<TyId> = (into[i].iter().map(|t| t.0)).chain([c.to]).collect();
        let shown = over[i].is_some()
            || targets.iter().any(|&r| {
                (seen.iter()).any(|&(t, _, how)| {
                    derived::shows_derived(cx, (c, &lost[i]), r, (t, how), in_keys, looks)
                })
            });
        if shown {
            left.shown.push(c.span);
        }
    }
}

/// Did this round, which found no error, leave out a field the program could see? Then the program
/// is checked again with those literals' own types.
pub(crate) fn grown(cx: &mut Ctx, assumed: &mut Apart) -> bool {
    let shown = std::mem::take(&mut cx.object_copies.left_out.shown);
    add(assumed, shown)
}

/// After a round with errors: the literals' own types may be what the program is written for (`c ?
/// { a: 2, ...n } : { a: 3 }`, `r.b`), so the next round has them; or they are what doesn't compile,
/// and it is checked without any. False: neither.
pub(crate) fn retry(cx: &mut Ctx, assumed: &mut Apart) -> bool {
    if assumed.off || error_count(cx) == 0 {
        return false;
    }
    if !assumed.at.is_empty() {
        *assumed = Apart {
            at: vec![],
            off: true,
        };
        return true;
    }
    let made = std::mem::take(&mut cx.object_copies.left_out.made);
    add(assumed, made.into_iter().map(|c| c.span).collect())
}

fn add(assumed: &mut Apart, found: Vec<Span>) -> bool {
    if assumed.off {
        return false;
    }
    let before = assumed.at.len();
    for s in found {
        if !assumed.at.contains(&s) {
            assumed.at.push(s);
        }
    }
    assumed.at.len() > before
}

/// Starts a round with what the rounds before found.
pub(crate) fn assume(cx: &mut Ctx, assumed: &Apart) {
    cx.object_copies.left_out.apart = assumed.clone();
}
