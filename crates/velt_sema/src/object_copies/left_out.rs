//! Object literals with a spread checked as the type of a value beside them, which has no room for
//! a field that only the spread gives (`body::expr::spread_lost`, #6115). The field is left out,
//! which is what costs less where nothing shows it: `const p = o ?? { a: 0, ...n }; p.a += 1`. Where
//! the program could tell (it prints, serializes, lists the keys of or converts to an `any` a value
//! that may hold the object, or tests it for that field), or doesn't compile, the check runs another
//! round (`crate::rounds`) in which the literal has a type of its own, and what holds both has their
//! union. A program that doesn't compile with that union is checked as before.
//!
//! So for a variable with a written type (`const x: A = { a: 2, ...n }`, #6344), whose type then has
//! room for those fields (`body::expr::spread_room`). Only what the program shows asks for it, not an
//! error (`x.b` stays one). Where a value of such a variable is refused as a copy, the variable is
//! given up, by the type and the name the copy is of; after any other error all of them are.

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
    /// The places of `made` that are variables with a written type.
    pub(super) written: Vec<Span>,
    /// The variables whose types have room: the first value, the name and the types made.
    pub(crate) rooms: Vec<(Span, String, Vec<TyId>)>,
    /// The copies refused: the type and the name of what was copied.
    pub(super) refused: Vec<(TyId, Option<String>)>,
    /// How many of the errors are literals that lose a field (`Copy::literal`).
    pub(super) lost: u32,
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
    /// The first values of variables with a written type, which has room for their fields.
    pub(super) written: Vec<Span>,
    /// The program doesn't compile with them.
    pub(super) off: bool,
    /// Those given up: the program doesn't compile with them.
    pub(super) given_up: Vec<Span>,
    /// It doesn't with any of `written`.
    pub(super) written_off: bool,
}

impl Apart {
    /// Does it say nothing a check doesn't begin with?
    pub(crate) fn is_none(&self) -> bool {
        let Apart {
            at,
            written,
            off,
            given_up,
            written_off,
        } = self;
        at.is_empty() && written.is_empty() && given_up.is_empty() && !off && !written_off
    }
}

impl Apart {
    /// Is `span` one of the places, or inside one?
    fn holds(&self, span: Span) -> bool {
        let i = (self.at).partition_point(|s| (s.file.0, s.lo) <= (span.file.0, span.lo));
        let last = i.checked_sub(1).map(|i| self.at[i]);
        last.is_some_and(|s| s.file == span.file && span.hi <= s.hi)
    }

    fn has_room(&self, span: Span) -> bool {
        self.written.contains(&span)
    }

    /// Every place in it.
    pub(crate) fn places(&self) -> impl Iterator<Item = Span> + '_ {
        (self.at.iter().chain(&self.written).chain(&self.given_up)).copied()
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
            literal: false,
            callees: vec![],
        });
    }

    pub(crate) fn is_off(&self) -> bool {
        self.apart.off
    }

    /// Notes that copy `c` is refused.
    pub(super) fn note_refused(&mut self, c: &Copy) {
        let name = |s: &String| s.split(['.', '[', '!']).next().unwrap_or(s).to_string();
        self.refused.push((c.from, c.source.as_ref().map(name)));
    }

    /// Is `t` a type with room that a variable got, not one the program names?
    pub(crate) fn is_room(&self, t: TyId) -> bool {
        self.rooms.iter().any(|r| r.2.contains(&t))
    }

    /// Has the written type of the variable whose first value is at `span` room for its fields?
    pub(crate) fn has_room(&self, span: Span) -> bool {
        self.apart.has_room(span)
    }

    /// Notes that the decisions at `span` are for a variable with a written type; false when those are
    /// given up.
    pub(crate) fn note_written(&mut self, span: Span) -> bool {
        let a = &self.apart;
        if a.off || a.written_off || a.given_up.contains(&span) {
            return false;
        }
        self.written.push(span);
        true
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
        .filter(|s| into.insert((s.part, s.into, &s.after, s.read_at_once)))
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
    let left = &mut cx.object_copies.left_out;
    let shown = std::mem::take(&mut left.shown);
    let written = std::mem::take(&mut left.written);
    let (written, own): (Vec<Span>, Vec<Span>) =
        shown.into_iter().partition(|s| written.contains(s));
    let before = assumed.written.len();
    for s in written {
        if !assumed.off && !assumed.has_room(s) {
            assumed.written.push(s);
        }
    }
    assumed.add(own) || assumed.written.len() > before
}

/// After a round with errors: the literals' own types may be what the program is written for (`c ?
/// { a: 2, ...n } : { a: 3 }`, `r.b`), so the next round has them; or they are what doesn't compile,
/// and it is checked without those of variables with a written type, or then without any. False:
/// neither.
pub(crate) fn retry(cx: &mut Ctx, assumed: &mut Apart) -> bool {
    if assumed.off || error_count(cx) == 0 {
        return false;
    }
    // A lost field that the program sees is an error too (`FnCx::note_lost_fields`), but for the
    // literals that get room for it.
    if grown(cx, assumed) {
        return true;
    }
    // Where that is all that is wrong, the program is, whatever the other literals' types.
    let left = &cx.object_copies.left_out;
    if left.lost as usize == error_count(cx) && left.refused.is_empty() {
        return false;
    }
    if !assumed.written.is_empty() {
        let refused = |types: &[TyId], name: &String| {
            (left.refused.iter())
                .any(|(t, of)| types.contains(t) && of.as_ref().is_none_or(|of| of == name))
        };
        // Or an error is in the value itself.
        let errors: Vec<Span> = (cx
            .diags
            .iter()
            .filter(|d| d.severity == velt_common::Severity::Error))
        .filter_map(|d| d.labels.first().map(|l| l.span))
        .collect();
        let inside = |at: &Span| {
            (errors.iter()).any(|e| e.file == at.file && at.lo <= e.lo && e.hi <= at.hi)
        };
        let up: Vec<Span> = (left.rooms.iter())
            .filter(|(at, name, types)| {
                assumed.has_room(*at) && (refused(types, name) || inside(at))
            })
            .map(|r| r.0)
            .collect();
        if up.is_empty() {
            assumed.written.clear();
            assumed.written_off = true;
        }
        assumed.written.retain(|s| !up.contains(s));
        assumed.given_up.extend(up);
        return true;
    }
    if !assumed.at.is_empty() {
        *assumed = Apart {
            off: true,
            ..Default::default()
        };
        return true;
    }
    let left = &mut cx.object_copies.left_out;
    let written = std::mem::take(&mut left.written);
    let made = std::mem::take(&mut left.made);
    let own = made.into_iter().map(|c| c.span);
    assumed.add(own.filter(|s| !written.contains(s)).collect())
}

/// Does a round with errors that ended in `cx` have literals for [`retry`]?
pub(crate) fn may_retry(cx: &Ctx) -> bool {
    let left = &cx.object_copies.left_out;
    !left.apart.off && (!left.made.is_empty() || !left.apart.at.is_empty())
}

/// May a literal checked as a `t` in the round that ended in `cx` keep fields in another that it lost?
pub(crate) fn may_keep(cx: &Ctx, t: TyId) -> bool {
    let left = &cx.object_copies.left_out;
    !left.apart.off && (!left.apart.at.is_empty() || left.made.iter().any(|c| c.to == t))
}

/// Starts a round with what the rounds before found.
pub(crate) fn assume(cx: &mut Ctx, assumed: &Apart) {
    cx.object_copies.left_out.apart = assumed.clone();
}
