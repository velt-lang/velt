//! Array literals whose elements' literal types TypeScript does not widen (#5562):
//! `["ltr" as const, "rtl" as const]` is a `("ltr" | "rtl")[]`, and so is `[a, b]` of two values
//! declared so (`body/expr/kept_elems.rs` tells which).
//!
//! TypeScript also lets such an array be used as a `string[]`, which Velt refuses for an array
//! that other code still sees with the narrower element type (`widen_fresh.rs`). An array
//! literal says no such type itself, so one whose literal types make the program an error that
//! way takes the type it is used as: `string[]`, or `("ltr" | "rtl")[]` for a `["ltr" as const]`
//! ([`Wider`]). A round that reports a mismatch of a value holding such an array ([`Ctx::note_kept_mismatch`]), or of a method only the wider array has, is followed by one with a wider type for
//! the array ([`grown`]): the literal that initializes the variable found there, or when the
//! round after still reports one, every kept array of that element type. A program without such an error takes no round.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{LitValue, TyId, TyKind};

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
}

crate::units::codec::structs! {
    KeptLiterals { widened, kept, mismatched, }
}

crate::units::codec::enums! {
    Wider {
        0 => Base,
        1 => With(literals),
    }
}

impl Ctx<'_> {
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
    /// (`dirs.forEach(log)` with `log: (s: string) => void`). `decl`: where the variable that
    /// is the value is declared.
    pub(crate) fn note_kept_mismatch(&mut self, expected: TyId, found: TyId, decl: Option<Span>) {
        if self.objects.kept_literals.kept.is_empty() {
            return;
        }
        let mut parts = FxHashSet::default();
        self.type_parts(found, 0, &mut parts);
        parts.remove(&found);
        if self.fn_like(found) {
            self.type_parts(expected, 0, &mut parts);
        }
        let wider = self.wider_for(expected, found);
        self.note_kept_parts(&parts, wider, decl);
    }

    /// An error of a method called on, or with parameters of, types `tys`, which the wider array
    /// may not have: `sort()` without a comparator is a method of `string[]`.
    pub(crate) fn note_kept_method(&mut self, tys: &[TyId]) {
        if self.objects.kept_literals.kept.is_empty() {
            return;
        }
        let mut parts = FxHashSet::default();
        for &t in tys {
            self.type_parts(t, 0, &mut parts);
        }
        self.note_kept_parts(&parts, Wider::Base, None);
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

    fn note_kept_parts(&mut self, parts: &FxHashSet<TyId>, wider: Wider, decl: Option<Span>) {
        let k = &mut self.objects.kept_literals;
        let mut why: Vec<Span> = (k.kept.iter())
            .filter(|(_, elem)| parts.contains(elem))
            .map(|(span, _)| *span)
            .collect();
        // `const dirs = [...]`: the first literal after the name, until a round has shown that
        // it was another.
        if let Some(d) = decl.filter(|_| k.widened.is_empty()) {
            let after = |s: &Span| s.file == d.file && s.lo >= d.lo;
            if let Some(own) = why.iter().copied().filter(after).min_by_key(|s| s.lo) {
                why = vec![own];
            }
        }
        k.mismatched
            .extend(why.into_iter().map(|s| (s, wider.clone())));
    }

    fn fn_like(&self, t: TyId) -> bool {
        let t = self.ty.core(t).unwrap_or(t);
        matches!(self.ty.kind(t), TyKind::FnPtr { .. })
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
            parts.extend(self.union_members(t).into_iter().flatten());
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
    let found = std::mem::take(&mut cx.objects.kept_literals.mismatched);
    if found.is_empty() || crate::error_count(cx) == 0 {
        return false;
    }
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
