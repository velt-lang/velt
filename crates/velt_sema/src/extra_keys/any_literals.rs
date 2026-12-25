//! The object literals whose own type is an `any` (`const o: any = { a: 1 }`, #6579): in Node such an
//! object takes any key (`o.b = 2`). Its type here is the literal's shape, and one that the program
//! writes a key through `any` which it lacks is among the types that keep them
//! (`crate::extra_keys`). An object of a declared type keeps its shape, unless it is that of such a
//! literal. A program without such a write pays nothing.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// What a check noted of them, in the program's own code.
#[derive(Clone, Default)]
pub(crate) struct AnyLiterals {
    /// The literals' types.
    types: FxHashSet<DefId>,
    /// The keys written through an `any` by name.
    keys: FxHashSet<String>,
    /// A key known only at run time is written.
    open: bool,
    /// A number known only at run time is: a key of a literal without fields, or with one a number
    /// names. More often it is the index of an array.
    number: bool,
}

/// A key written through an `any`.
pub(crate) enum Written<'k> {
    Name(&'k str),
    Number,
    Open,
}

impl AnyLiterals {
    pub(crate) fn note(&mut self, literal: DefId) {
        self.types.insert(literal);
    }

    pub(crate) fn write(&mut self, key: Written<'_>) {
        match key {
            Written::Name(k) => _ = self.keys.insert(k.to_string()),
            Written::Number => self.number = true,
            Written::Open => self.open = true,
        }
    }
}

impl Ctx<'_> {
    /// Is `t` the type of an object literal held as an `any` that a write may give a key it lacks?
    pub(crate) fn grown_literal(&self, t: TyId) -> bool {
        matches!(*self.ty.kind(t), TyKind::Adt(d, _) if grows(self, d))
    }
}

/// The types of those literals that a write may give a key they lack, sorted.
pub(super) fn grown(cx: &Ctx) -> Vec<DefId> {
    let types = cx.any_literals.types.iter().copied();
    let mut out: Vec<DefId> = types.filter(|&d| grows(cx, d)).collect();
    out.sort_unstable();
    out
}

/// Is `d` one of them ([`grown`])?
fn grows(cx: &Ctx, d: DefId) -> bool {
    let lits = &cx.any_literals;
    if !lits.types.contains(&d) || !super::keeps(cx, d) {
        return false;
    }
    let Some(a) = cx.adt(d) else { return false };
    let has = |k: &str| a.fields.iter().any(|f| f.name == k);
    let digits = |k: &str| k.starts_with(|c: char| c.is_ascii_digit());
    lits.open
        || lits.keys.iter().any(|k| !has(k))
        || lits.number && (a.fields.is_empty() || a.fields.iter().any(|f| digits(&f.name)))
}

/// Is there one ([`grown`])?
pub(crate) fn any_grown(cx: &Ctx) -> bool {
    cx.any_literals.types.iter().any(|&d| grows(cx, d))
}
