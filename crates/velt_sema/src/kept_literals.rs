//! Array literals whose elements' literal types TypeScript does not widen (#5562):
//! `["ltr" as const, "rtl" as const]` is a `("ltr" | "rtl")[]`, and so is `[a, b]` of two values
//! declared so (`body/expr/kept_elems.rs` tells which).
//!
//! TypeScript also lets such an array be used as a `string[]`, which Velt refuses for an array
//! that other code still sees with the narrower element type (`widen_fresh.rs`). An array
//! literal says no such type itself, so one whose literal types make the program an error that
//! way takes the type it is used as: `string[]`, or `("ltr" | "rtl")[]` for a `["ltr" as const]`
//! ([`Wider`]). A round that reports a mismatch of a value holding such an array ([`Ctx::note_kept_mismatch`]), of a method only the wider array has, or of
//! an array made `any`, is followed by one with a wider type for
//! the array ([`grown`]): the literal that initializes the variable found there, or when the
//! round after still reports one, every kept array of that element type. A program without such an error takes no round.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{LitValue, TyId, TyKind};

/// The value a literal array is looked for in: where it is written, and where the variable that
/// it is, is declared.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    pub(crate) at: Span,
    pub(crate) decl: Option<Span>,
}

/// How deep a mismatched type is searched for a kept array.
const MAX_DEPTH: u32 = 8;

/// The element type of an array literal found too narrow: the base type of its elements
/// (`string`), or a union with these literals.
#[derive(Clone, PartialEq)]
pub(crate) enum Wider {
    Base,
    With(Vec<LitValue>),
}

/// This round's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct KeptLiterals {
    /// The array literals the rounds before found too narrow, by their spans.
    widened: Vec<(Span, Wider)>,
    /// The array literals of this round that keep their literal types, and their element type.
    kept: Vec<(Span, TyId)>,
    /// The array literals of this round a mismatch was reported for.
    mismatched: Vec<(Span, Wider)>,
    /// Those a value held as `any` or `unknown` may hold.
    dynamic: Vec<Span>,
    /// The value being made `any` is only read.
    only_read: bool,
}

crate::units::codec::structs! {
    KeptLiterals { widened, kept, mismatched, dynamic, only_read, }
}

crate::units::codec::enums! {
    Wider {
        0 => Base,
        1 => With(literals),
    }
}

impl Ctx<'_> {
    /// Does an array literal of this round keep its elements' literal types?
    pub(crate) fn keeps_literals(&self) -> bool {
        !self.objects.kept_literals.kept.is_empty()
    }

    /// Sets whether the value being made `any` is only read, and gives what it was.
    pub(crate) fn kept_literals_only_read(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.objects.kept_literals.only_read, on)
    }

    /// Did an earlier round find the array literal at `span` too narrow?
    pub(crate) fn kept_literals_widened(&self, span: Span) -> bool {
        self.wider(span) == Some(&Wider::Base)
    }

    fn wider(&self, span: Span) -> Option<&Wider> {
        let widened = &self.objects.kept_literals.widened;
        widened.iter().find(|(s, _)| *s == span).map(|(_, w)| w)
    }

    /// The literal types an earlier round found the array literal at `span` needs besides those
    /// of its elements.
    pub(crate) fn kept_literals_with(&mut self, span: Span) -> Vec<TyId> {
        match self.wider(span).cloned() {
            Some(Wider::With(vs)) => vs.into_iter().map(|v| self.lit_type(v)).collect(),
            _ => vec![],
        }
    }

    /// The array literal at `span` keeps its elements' literal types, with elements `elem`.
    pub(crate) fn note_kept_literals(&mut self, span: Span, elem: TyId) {
        self.objects.kept_literals.kept.push((span, elem));
    }

    /// A value of type `found` does not convert to `expected`: the arrays that keep their
    /// literal types it may hold are why, or a function's parameter of one's element type
    /// (`dirs.forEach(log)` with `log: (s: string) => void`).
    pub(crate) fn note_kept_mismatch(&mut self, expected: TyId, found: TyId, value: Option<Held>) {
        if !self.keeps_literals() {
            return;
        }
        let wider = self.wider_for(expected, found);
        let mut parts = self.kept_parts(found);
        if wider == Wider::Base {
            // `c ? [v.kind] : ["none"]`, `a = b`: the array expected is the narrow one.
            parts.extend(self.kept_parts(expected));
            // An element of an array widened by an earlier round, given to one that is not
            // (`xs.sort(); ys.indexOf(xs[0])`). In the first round it is a value TypeScript
            // refuses too (`ys.push("other")`).
            let later = !self.objects.kept_literals.widened.is_empty();
            if later && self.widened(expected) == found {
                parts.insert(expected);
            }
        }
        let why = self.kept_with(&parts, value);
        let k = &mut self.objects.kept_literals;
        (k.mismatched).extend(why.into_iter().map(|s| (s, wider.clone())));
    }

    /// A value of type `from` becomes a `to` that is `any` or `unknown`, or holds one: what is
    /// written to its arrays through that is not known, so an array literal in it has the wide
    /// type, as TypeScript lets anything be written there. Not a reason to report anything: the
    /// round that finds it is followed by another all the same.
    pub(crate) fn note_kept_dynamic(&mut self, from: TyId, to: TyId, value: Held) {
        if self.objects.kept_literals.only_read {
            return;
        }
        let mut into = FxHashSet::default();
        self.type_parts(to, 0, &mut into);
        if !into.iter().any(|&t| self.dynamic(t).is_some()) {
            return;
        }
        let parts = self.kept_parts(from);
        let why = self.kept_with(&parts, Some(value));
        self.objects.kept_literals.dynamic.extend(why);
    }

    /// The types `t` is made of, without itself.
    fn kept_parts(&mut self, t: TyId) -> FxHashSet<TyId> {
        let mut parts = FxHashSet::default();
        self.type_parts(t, 0, &mut parts);
        parts.remove(&t);
        parts
    }

    /// An error of a method called on, or with parameters of, types `tys`, which the wider array
    /// may not have: `sort()` without a comparator is a method of `string[]`.
    pub(crate) fn note_kept_method(&mut self, tys: &[TyId]) {
        if !self.keeps_literals() {
            return;
        }
        let mut parts = FxHashSet::default();
        for &t in tys {
            self.type_parts(t, 0, &mut parts);
        }
        // `c ? [v.kind] : names`: an array of the union of both element types.
        for t in parts.clone() {
            let members = self.union_members(t).unwrap_or_default();
            let kept: Vec<TyId> = (self.objects.kept_literals.kept.iter())
                .map(|(_, elem)| *elem)
                .collect();
            for k in kept {
                let of = self.union_members(k).unwrap_or_else(|| vec![k]);
                if of.iter().all(|m| members.contains(m)) {
                    parts.insert(k);
                }
            }
        }
        let why = self.kept_with(&parts, None);
        let k = &mut self.objects.kept_literals;
        (k.mismatched).extend(why.into_iter().map(|s| (s, Wider::Base)));
    }

    /// What an array of type `found` needs to be used as `expected`.
    fn wider_for(&mut self, expected: TyId, found: TyId) -> Wider {
        let core = |cx: &Self, t: TyId| cx.ty.core(t).unwrap_or(t);
        let (mut e, mut f) = (core(self, expected), core(self, found));
        while let (Some(x), Some(y)) = (self.ty.array_elem(e), self.ty.array_elem(f)) {
            (e, f) = (core(self, x), core(self, y));
        }
        let (Some(want), Some(have)) = (self.literals_of(e), self.literals_of(f)) else {
            return Wider::Base;
        };
        match have.iter().all(|v| want.contains(v)) {
            true => Wider::With(want),
            false => Wider::Base,
        }
    }

    /// The values of literal type `t`, or of a union of literal types.
    fn literals_of(&mut self, t: TyId) -> Option<Vec<LitValue>> {
        let members = self.union_members(t).unwrap_or_else(|| vec![t]);
        members.into_iter().map(|m| self.lit_value(m)).collect()
    }

    /// The array literals of this round with an element type in `parts` that `value` may hold:
    /// those written in it, else the one its variable is initialized with (`const dirs = [...]`:
    /// the first after the name), else all. A round after shows when it was not the variable's,
    /// and takes all.
    fn kept_with(&self, parts: &FxHashSet<TyId>, value: Option<Held>) -> Vec<Span> {
        let k = &self.objects.kept_literals;
        let all: Vec<Span> = (k.kept.iter())
            .filter(|(_, elem)| parts.contains(elem))
            .map(|(span, _)| *span)
            .collect();
        let Some(Held { at, decl }) = value else {
            return all;
        };
        let inside = |s: &Span| s.file == at.file && at.lo <= s.lo && s.hi <= at.hi;
        let written: Vec<Span> = all.iter().copied().filter(inside).collect();
        if !written.is_empty() {
            return written;
        }
        let after = |s: &Span| decl.is_some_and(|d| s.file == d.file && s.lo >= d.lo);
        let own = (all.iter().copied()).filter(after).min_by_key(|s| s.lo);
        match own.filter(|_| k.widened.is_empty()) {
            Some(own) => vec![own],
            None => all,
        }
    }

    /// `t` and the types it is made of.
    fn type_parts(&mut self, t: TyId, depth: u32, out: &mut FxHashSet<TyId>) {
        if depth > MAX_DEPTH || !out.insert(t) {
            return;
        }
        let mut parts = crate::types::contents(self.ty.kind(t));
        if let TyKind::Adt(d, _) = *self.ty.kind(t) {
            // An object literal's fields (`{ dirs: ["ltr" as const] }`), a union's members.
            let fields = self.adt(d).filter(|a| a.kind == crate::hir::AdtKind::Anon);
            parts.extend(fields.iter().flat_map(|a| a.fields.iter().map(|f| f.ty)));
            // Not a union's literal types: one of them alone is no array's element here.
            let members = self.union_members(t).unwrap_or_default();
            parts.retain(|p| !members.contains(p));
            parts.extend(members.into_iter().filter(|&m| self.lit_value(m).is_none()));
        }
        for p in parts {
            self.type_parts(p, depth + 1, out);
        }
    }
}

/// Did this round report a mismatch of array literals that keep their literal types (module
/// docs)? Then they are added to `widened` (`lazy_std::Assumed::widened_literals`), and the
/// program is checked again. One that needs two different types takes its base type, so each
/// literal is changed twice at most.
pub(crate) fn grown(cx: &mut Ctx, widened: &mut Vec<(Span, Wider)>) -> bool {
    let k = &mut cx.objects.kept_literals;
    let mut found = std::mem::take(&mut k.mismatched);
    let dynamic = std::mem::take(&mut k.dynamic);
    if crate::error_count(cx) == 0 {
        found.clear();
    }
    found.extend(dynamic.into_iter().map(|s| (s, Wider::Base)));
    let mut grown = false;
    for (s, w) in found {
        match widened.iter_mut().find(|(x, _)| *x == s) {
            None => widened.push((s, w)),
            Some((_, was)) if *was != w && *was != Wider::Base => *was = Wider::Base,
            Some(_) => continue,
        }
        grown = true;
    }
    grown
}

/// Start a round with the array literals the rounds before found too narrow.
pub(crate) fn assume(cx: &mut Ctx, widened: &[(Span, Wider)]) {
    cx.objects.kept_literals = KeptLiterals {
        widened: widened.to_vec(),
        ..KeptLiterals::default()
    };
}
