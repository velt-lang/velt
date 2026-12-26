//! Array literals whose elements' literal types TypeScript does not widen (#5562):
//! `["ltr" as const, "rtl" as const]` is a `("ltr" | "rtl")[]`, and so is `[a, b]` of two values
//! declared so (`body/expr/kept_elems.rs` tells which).
//!
//! TypeScript also lets such an array be used as a `string[]`, and lets anything be written to
//! it once it is an `any`, both of which stop a Velt array of literal types. So an array
//! literal is of the wide type (`string[]`) until the program needs the other: each one that
//! could keep its literal types is noted ([`Ctx::note_kept_candidate`]), and so is each
//! mismatch that literal types would solve ([`Ctx::ask_literals`]: `string` where a `Dir` is
//! expected). When a check ends with errors and some of them ask, the program is checked once
//! more with the array literals those values come from (`flow`) keeping their literal types
//! ([`retries`], which has more such checks). If that check has errors too, the first one's are
//! reported, or those of them it still has ([`only_fewer`]). A program without errors is checked
//! as if this were not here.
//!
//! A literal under an `as const` outside an array (`{ t: "b" as const }`, `{ t: "b" } as const`,
//! `const s = "b" as const`) goes the same way: a `string`, as an object of a `"b"` doesn't convert
//! to one of a `string`, until a mismatch asks for the `"b"`, or a test of it (`tag_tests`). So does
//! a class's field `kind = "b" as const`, which a member missing on a union of such classes asks for
//! as well.
//!
//! So does an array literal of different types `as const` (`["a", { id: 7 }] as const`, #6287): an
//! array of their union, which may be written through a cast, until errors are left after every
//! other check but those for tags; then those whose values the errors are about are TypeScript's tuples
//! ([`Ctx::const_tuple_at`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Diagnostics, Span};

use crate::ctx::Ctx;
use crate::hir::{LitValue, TyId};

#[path = "kept_literals_flow.rs"]
mod flow;
#[path = "retries.rs"]
pub(crate) mod retries;

use super::asked_defaults::LeftOut;
use super::asked_guards::{self, GuardCalls};

/// What the next check of a program with errors assumes: the array literals that keep their
/// literal types ([`KeptLiterals::narrowed`]), with none those `super::number_reads` reads
/// otherwise, the calls of type guards that narrow (`asked_guards`), and the functions whose
/// defaulted parameters callers may leave out (`asked_defaults`).
#[derive(Clone, Default)]
pub(crate) struct Kept {
    literals: Vec<(Span, Vec<LitValue>)>,
    guards: Vec<Span>,
    /// The mixed array literals `as const` that are tuples, and what is in them.
    tuples: Vec<Span>,
    pub(crate) left_out: Vec<Span>,
    /// The groups of matches in object and array literals (`expr/group_locals.rs`) that are the `""`
    /// of a `string` where they are missing, not `undefined`; whether all are.
    groups: Vec<Span>,
    all_groups: bool,
}

impl Kept {
    /// Does it say nothing a check doesn't begin with?
    pub(crate) fn is_none(&self) -> bool {
        let Kept {
            literals,
            guards,
            tuples,
            left_out,
            groups,
            all_groups,
        } = self;
        literals.is_empty()
            && [guards, tuples, left_out, groups]
                .iter()
                .all(|s| s.is_empty())
            && !all_groups
    }

    /// Every place in it.
    pub(crate) fn places(&self) -> impl Iterator<Item = Span> + '_ {
        let literals = self.literals.iter().map(|(s, _)| s);
        let more = self.guards.iter().chain(&self.tuples).chain(&self.left_out);
        literals.chain(more).chain(&self.groups).copied()
    }
}

/// Array literals and literals, each with the literals its type has besides its own.
type Literals = Vec<(Span, Vec<LitValue>)>;

/// How deep the types of a mismatch are compared.
const MAX_DEPTH: u32 = 8;

/// This round's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct KeptLiterals {
    /// The array literals that keep their literal types in this round, each with the literals
    /// its element type has besides its elements' (`["ltr" as const]` used as a `Dir[]`).
    narrowed: Vec<(Span, Vec<LitValue>)>,
    /// The array literals of this round that could, with their elements' literals (none: not
    /// known).
    candidates: Vec<(Span, Vec<LitValue>)>,
    asked: Vec<Ask>,
    /// The calls of type guards (`asked_guards`).
    pub(crate) guards: GuardCalls,
    /// The mixed array literals `as const` that are tuples in this round, and what is in them.
    tuples: Vec<Span>,
    /// Those the program has.
    mixed: Vec<Span>,
    /// The functions whose callers may leave out a parameter (`asked_defaults`).
    pub(crate) left_out: LeftOut,
    /// The groups in literals that are texts in this round, and those that are not.
    group_texts: Vec<Span>,
    all_group_texts: bool,
    groups: Vec<Span>,
    /// Those of `groups` that a `let` without a type is assigned.
    pub(crate) let_groups: Vec<Span>,
}

/// A mismatch that literal types would solve.
#[derive(Clone)]
struct Ask {
    /// Where the value is, if the array literal is to be found from it.
    at: Option<Span>,
    /// The literal types expected of it (none: some, not known which).
    literals: Vec<LitValue>,
    /// They are expected inside its type: an array literal needs all of them, as an array
    /// converts to no other.
    inside: bool,
}

/// The places of a type where another of the same form has literal types.
#[derive(Default)]
struct Wanted {
    /// The literals of each, and how deep it is.
    places: Vec<(Vec<LitValue>, u32)>,
    /// The pairs of types looked at: a recursive type refers to itself.
    seen: FxHashSet<(TyId, TyId)>,
}

crate::units::codec::structs! {
    Kept { literals, guards, left_out, tuples, groups, all_groups, }
    KeptLiterals {
        narrowed, candidates, asked, guards, left_out, tuples, mixed, group_texts, all_group_texts, let_groups,
        groups,
    }
    Ask { at, literals, inside, }
}

impl Ctx<'_> {
    /// Does the array literal at `span` keep its elements' literal types in this round?
    pub(crate) fn keeps_literals(&self, span: Span) -> bool {
        self.objects.kept_literals.at(span).is_some()
    }

    /// Does some literal or array literal keep its literal types in this round?
    pub(crate) fn keeps_some_literal(&self) -> bool {
        !self.objects.kept_literals.narrowed.is_empty()
    }

    /// Is the mixed array literal `as const` at `span` a tuple in this round? Notes that the
    /// program has it.
    pub(crate) fn const_tuple_at(&mut self, span: Span) -> bool {
        let k = &mut self.objects.kept_literals;
        k.mixed.push(span);
        let around = |t: &Span| t.file == span.file && t.lo <= span.lo && span.hi <= t.hi;
        k.tuples.iter().any(around)
    }

    /// The literal types the array literal at `span` has besides its elements'.
    pub(crate) fn kept_literals_with(&mut self, span: Span) -> Vec<TyId> {
        let more = self.objects.kept_literals.at(span).cloned();
        (more.into_iter().flatten())
            .map(|v| self.lit_type(v))
            .collect()
    }

    /// The array literal at `span` could keep the literal types `literals` of its elements.
    pub(crate) fn note_kept_candidate(&mut self, span: Span, literals: Vec<LitValue>) {
        let k = &mut self.objects.kept_literals;
        k.candidates.push((span, literals));
    }

    /// The value at `at`, a `found`, does not convert to `expected`: noted if it would with the
    /// literal types it comes from.
    pub(crate) fn ask_literals(&mut self, expected: TyId, found: TyId, at: Span) {
        let mut asked = Wanted::default();
        self.literals_wanted(expected, found, 0, &mut asked);
        // A function's parameter the other way (`dirs.forEach(run)` with `run(d: Dir)`): the
        // array is not in the value.
        let traced = !asked.places.is_empty();
        if !traced {
            asked.seen.clear();
            self.literals_wanted(found, expected, 0, &mut asked);
        }
        for (literals, depth) in asked.places {
            self.objects.kept_literals.asked.push(Ask {
                at: traced.then_some(at),
                literals,
                inside: depth > 0,
            });
        }
    }

    /// The value at `at` is a key or meets a bound that only a literal type can.
    pub(crate) fn ask_some_literal(&mut self, at: Span) {
        self.objects.kept_literals.asked.push(Ask {
            at: Some(at),
            literals: vec![],
            inside: false,
        });
    }

    /// Literals `v` that could keep their type are to keep it.
    pub(crate) fn ask_literal(&mut self, v: LitValue) {
        self.objects.kept_literals.asked.push(Ask {
            at: None,
            literals: vec![v],
            inside: false,
        });
    }

    /// Where `want` has literal types and `have`, a type of the same form, their base type: the
    /// literals of each such place, and how deep it is.
    fn literals_wanted(&mut self, want: TyId, have: TyId, depth: u32, out: &mut Wanted) {
        if want == have || depth > MAX_DEPTH || !out.seen.insert((want, have)) {
            return;
        }
        let have = self.ty.core(have).unwrap_or(have);
        let want = self.ty.core(want).unwrap_or(want);
        if let Some(ls) = self.literals_of(want) {
            // A number literal is an integer's or a float's; `number[]` holds either.
            let base = self.widened(want);
            if base == have || (self.ty.is_numeric(base) && self.ty.is_numeric(have)) {
                out.places.push((ls, depth));
            }
            return;
        }
        // A union of values made with different tags: each of them.
        if let Some(members) = self.union_members(have) {
            for h in members {
                self.literals_wanted(want, h, depth, out);
            }
            return;
        }
        // A union of object types told apart by a literal: whichever the value is of.
        if let Some(members) = self.union_members(want) {
            for m in members {
                self.literals_wanted(m, have, depth, out);
            }
            return;
        }
        if let (Some(w), Some(h)) = (self.kept_fields(want), self.kept_fields(have)) {
            for (name, w) in w {
                if let Some((_, h)) = h.iter().find(|(n, _)| *n == name) {
                    self.literals_wanted(w, *h, depth + 1, out);
                }
            }
            return;
        }
        let parts = |cx: &Self, t: TyId| crate::types::contents(cx.ty.kind(t));
        let (w, h) = (parts(self, want), parts(self, have));
        if w.len() == h.len() {
            for (w, h) in w.into_iter().zip(h) {
                self.literals_wanted(w, h, depth + 1, out);
            }
        }
    }

    /// The names and types of an object type's fields.
    fn kept_fields(&mut self, t: TyId) -> Option<Vec<(String, TyId)>> {
        let crate::hir::TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        let a = self.adt(d)?;
        if a.kind == crate::hir::AdtKind::Class {
            return None;
        }
        let fields: Vec<(String, TyId)> = a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect();
        Some(
            fields
                .into_iter()
                .map(|(n, t)| (n, self.subst(t, &args)))
                .collect(),
        )
    }

    /// The values of literal type `t`, or of a union of literal types.
    pub(crate) fn literals_of(&mut self, t: TyId) -> Option<Vec<LitValue>> {
        let members = self.union_members(t).unwrap_or_else(|| vec![t]);
        members.into_iter().map(|m| self.lit_value(m)).collect()
    }
}

impl KeptLiterals {
    /// May errors ask for literal types, for the narrowing of a guard's call, or for tuples?
    fn may_ask(&self) -> bool {
        !self.asked.is_empty()
            || self.guards.any()
            || !self.mixed.is_empty()
            || !self.groups.is_empty()
    }

    /// Does the value at `span` ask for literal types?
    fn asked_at(&self, span: Span) -> bool {
        self.asked.iter().any(|a| a.at == Some(span))
    }

    /// Does the group at `span`, in a literal, keep its `undefined` in this round? Notes it then.
    pub(crate) fn group_kept(&mut self, span: Span) -> bool {
        let kept = !self.all_group_texts && !self.group_texts.contains(&span);
        if kept && !self.groups.contains(&span) {
            self.groups.push(span);
        }
        kept
    }

    /// Is there a literal or an array literal that could keep its literal types?
    fn has_candidates(&self) -> bool {
        !self.candidates.is_empty()
    }

    fn at(&self, span: Span) -> Option<&Vec<LitValue>> {
        self.narrowed
            .iter()
            .find(|(s, _)| *s == span)
            .map(|(_, l)| l)
    }
}

/// What the errors of the check that ended in `cx` ask the next to assume, and what the last ones do
/// when errors are left: with the tags tested, then with every tag of those names (`tag_tests`).
fn asked(cx: &mut Ctx) -> (Kept, [Kept; 2]) {
    let mut k = std::mem::take(&mut cx.objects.kept_literals);
    cx.objects.kept_literals.guards.several = std::mem::take(&mut k.guards.several);
    let guards = asked_guards::chosen(cx, &k.guards);
    let left_out = k.left_out.chosen();
    let [asked, tags, named] = literals(cx, &k).unwrap_or_default().map(|literals| Kept {
        literals,
        guards: guards.clone(),
        left_out: left_out.clone(),
        ..Kept::default()
    });
    (asked, [tags, named])
}

/// The array literals the next check keeps the literal types of (module docs): those the values
/// of the mismatches come from, whose literals are among the ones expected; those and the tags
/// tested; those and every tag of their names.
fn literals(cx: &Ctx, k: &KeptLiterals) -> Option<[Literals; 3]> {
    let tags = match cx.tag_tests.may_cause(cx.diags.iter()) {
        true => cx.tag_tests.found(),
        false => &[],
    };
    if (k.asked.is_empty() && tags.is_empty()) || k.candidates.is_empty() {
        return None;
    }
    let mut flow = flow::Flow::of(cx, k.candidates.iter().map(|(s, _)| *s));
    let mut out: Literals = vec![];
    // Where each is in `out`.
    let mut kept: FxHashMap<Span, usize> = FxHashMap::default();
    for ask in &k.asked {
        let fits = |ls: &[LitValue]| {
            ask.literals.is_empty() || ls.iter().all(|l| ask.literals.contains(l))
        };
        // Whether each is a copy of what is asked for (`[...dirs, "up" as const]`), whose own
        // type need not be the one expected.
        let from = ask.at.map_or_else(Vec::new, |at| flow.arrays(at));
        let from = from
            .into_iter()
            .map(|(i, copied)| (&k.candidates[i], copied));
        let mut found: Vec<(Span, bool)> = from
            .filter(|((_, ls), _)| fits(ls))
            .map(|((s, _), copied)| (*s, copied))
            .collect();
        if found.is_empty() && !ask.literals.is_empty() {
            // It comes from one in a way the walk does not follow.
            let all = (k.candidates.iter()).filter(|(_, ls)| !ls.is_empty() && fits(ls));
            found = all.map(|(s, _)| (*s, false)).collect();
        }
        for (s, copied) in found {
            let at = *kept.entry(s).or_insert_with(|| {
                out.push((s, vec![]));
                out.len() - 1
            });
            for l in ask.literals.iter().filter(|_| ask.inside && !copied) {
                if !out[at].1.contains(l) {
                    out[at].1.push(l.clone());
                }
            }
        }
    }
    if tags.is_empty() {
        return Some([out.clone(), out.clone(), out]);
    }
    let mut tested = out.clone();
    let mut named = out.clone();
    let known: FxHashSet<Span> = out.iter().map(|(s, _)| *s).collect();
    let (mut in_tested, mut in_named) = (known.clone(), known);
    for (at, name) in tags {
        let from: FxHashSet<usize> = flow.arrays(*at).into_iter().map(|(i, _)| i).collect();
        let members: Vec<usize> = (0..k.candidates.len())
            .filter(|&i| flow.is_member(k.candidates[i].0, name))
            .collect();
        let near = members.iter().any(|i| from.contains(i));
        for i in members {
            let s = k.candidates[i].0;
            if (!near || from.contains(&i)) && in_tested.insert(s) {
                tested.push((s, vec![]));
            }
            if in_named.insert(s) {
                named.push((s, vec![]));
            }
        }
    }
    Some([out, tested, named])
}

/// Of a program that has errors both without kept literal types (`before`) and `with` them: is
/// each of the second's among the first's? Then those are reported, which leaves out the ones
/// the literal types solved; else the first's.
pub(crate) fn only_fewer(before: &[Diagnostic], with: &[Diagnostic]) -> bool {
    let key = |d: &Diagnostic| {
        let at = d.labels.first().map(|l| l.span);
        (d.message.clone(), d.notes.clone(), at)
    };
    let known: FxHashSet<_> = before.iter().map(key).collect();
    with.iter()
        .filter(|d| d.is_error())
        .all(|d| known.contains(&key(d)))
}

/// The diagnostics to report ([`only_fewer`]).
pub(crate) fn reported(before: Diagnostics, with: Diagnostics) -> Diagnostics {
    match only_fewer(&before, &with) {
        true => with,
        false => before,
    }
}

/// Start a round with what [`retries`] gave for it (nothing: the first).
pub(crate) fn assume(cx: &mut Ctx, kept: &Kept) {
    super::number_reads::assume(cx, &kept.literals);
    cx.objects.kept_literals = KeptLiterals {
        narrowed: kept.literals.clone(),
        guards: GuardCalls::assuming(kept.guards.clone()),
        tuples: kept.tuples.clone(),
        left_out: LeftOut::assuming(kept.left_out.clone()),
        group_texts: kept.groups.clone(),
        all_group_texts: kept.all_groups,
        ..KeptLiterals::default()
    };
}
