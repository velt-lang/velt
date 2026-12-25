//! Object literals with a spread checked as the type of a value beside them, which has no room for
//! a field that only the spread gives (`body::expr::spread_lost`, #6115). The field is left out,
//! which is what costs less where nothing shows it: `const p = o ?? { a: 0, ...n }; p.a += 1`. Where
//! the program could tell (it prints, serializes, lists the keys of or converts to an `any` a value
//! that may hold the object, or tests it for that field), or doesn't compile, the check runs another
//! round (`crate::rounds`) in which the literal has a type of its own, and what holds both has their
//! union. A program that doesn't compile with that union is checked as before.

use rustc_hash::FxHashSet;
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
    /// The literals that lost a field, as copies of an object that has more than their type (which is
    /// not looked for: `Copy::from` is the type too): `Copy::absent` has the lost fields, and
    /// `Copy::span` is where the decision is made.
    pub(crate) made: Vec<Copy>,
    /// Of those, the places where the program could tell.
    pub(super) shown: Vec<Span>,
}

/// Where a place comes: by file and start, one around another first.
fn place(s: &Span) -> (u32, u32, std::cmp::Reverse<u32>) {
    (s.file.0, s.lo, std::cmp::Reverse(s.hi))
}

/// What the rounds before found.
#[derive(Clone, Default)]
pub(crate) struct Apart {
    /// In order ([`place`]), none inside another.
    pub(super) at: Vec<Span>,
    /// The program doesn't compile with them.
    pub(super) off: bool,
}

impl Apart {
    /// Is `span` one of the places, or inside one?
    fn holds(&self, span: Span) -> bool {
        let i = (self.at).partition_point(|s| (s.file.0, s.lo) <= (span.file.0, span.lo));
        let last = i.checked_sub(1).map(|i| self.at[i]);
        last.is_some_and(|s| s.file == span.file && span.hi <= s.hi)
    }

    /// Adds `found`: whether one is new.
    fn add(&mut self, mut found: Vec<Span>) -> bool {
        found.retain(|s| !self.holds(*s));
        if self.off || found.is_empty() {
            return false;
        }
        self.at.extend(found);
        self.at.sort_by_key(place);
        self.at
            .dedup_by(|s, before| s.file == before.file && s.hi <= before.hi);
        true
    }
}

impl LeftOut {
    /// Has the literal at `span` (or what it is in) a type of its own?
    pub(crate) fn has_own(&self, span: Span) -> bool {
        self.apart.holds(span)
    }

    /// Notes that a literal checked as a `to` because of the decision at `span` kept `fields` and lost
    /// `absent`.
    pub(crate) fn note(
        &mut self,
        to: TyId,
        (fields, absent): (Vec<String>, Vec<String>),
        span: Span,
    ) {
        if self.apart.off {
            return;
        }
        self.made.push(Copy {
            from: to,
            to,
            fields,
            absent,
            span,
            source: None,
            fresh: true,
            in_order: false,
            generic: false,
            record: false,
            assign: false,
            callees: vec![],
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
    // Literals of the same types are asked for once, as are the spreads: a program may have many.
    let mut asked = FxHashSet::default();
    let distinct = |c: &&Copy| asked.insert((c.to, c.absent.clone()));
    let copies: Vec<Copy> = left.made.iter().filter(distinct).cloned().collect();
    let mut into = FxHashSet::default();
    let spreads: Vec<derived::SpreadInto> = (spreads.iter())
        .filter(|s| into.insert((s.part, s.into, &s.after)))
        .map(|s| derived::SpreadInto {
            after: s.after.clone(),
            ..*s
        })
        .collect();
    let lost: Vec<Vec<String>> = copies.iter().map(|c| c.absent.clone()).collect();
    let (into, _, over) = derived::derived_targets(cx, &copies, &lost, &spreads);
    let mut shown = FxHashSet::default();
    for (i, c) in copies.iter().enumerate() {
        crate::check_work::add_left_out((spreads.len() + seen.len()) as u64);
        let targets: Vec<TyId> = (into[i].iter().map(|t| t.0)).chain([c.to]).collect();
        let sees = over[i].is_some()
            || targets.iter().any(|&r| {
                (seen.iter()).any(|&(t, _, how)| {
                    derived::shows_derived(cx, (c, &lost[i]), r, (t, how), in_keys, looks)
                })
            });
        if sees {
            shown.insert((c.to, &c.absent));
        }
    }
    let at = left
        .made
        .iter()
        .filter(|c| shown.contains(&(c.to, &c.absent)));
    left.shown = at.map(|c| c.span).collect();
}

/// Did this round, which found no error, leave out a field the program could see? Then the program
/// is checked again with those literals' own types.
pub(crate) fn grown(cx: &mut Ctx, assumed: &mut Apart) -> bool {
    let shown = std::mem::take(&mut cx.object_copies.left_out.shown);
    assumed.add(shown)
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
    assumed.add(made.into_iter().map(|c| c.span).collect())
}

/// Does a round with errors that ended in `cx` have literals for [`retry`]?
pub(crate) fn may_retry(cx: &Ctx) -> bool {
    let left = &cx.object_copies.left_out;
    !left.apart.off && (!left.made.is_empty() || !left.apart.at.is_empty())
}

/// Starts a round with what the rounds before found.
pub(crate) fn assume(cx: &mut Ctx, assumed: &Apart) {
    cx.object_copies.left_out.apart = assumed.clone();
}
