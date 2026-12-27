//! Which types can hold a value of one of many ([`HeldBy`]): a program with thousands of copies asks
//! it of each copy's type, of every type it makes dynamic. What the types hold is walked once for all
//! of them, and the few that may be the one asked about are found by what [`super::related`] types
//! have in common ([`Key`]), not by comparing it with each.

use rustc_hash::{FxHashMap, FxHashSet};

use super::alike::{self, Shape};
use super::{holders, laid_out, related};
use crate::collect::extended_layouts::redirect_twins;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

/// The types walked, and for each type asked about the ones that can hold a value of it.
#[derive(Default)]
pub(super) struct HeldBy {
    types: Vec<TyId>,
    /// Where each is in `types`; the lists below are by that number.
    at: FxHashMap<TyId, usize>,
    /// What each holds itself, and what holds it so.
    parts: Vec<Vec<usize>>,
    holders: Vec<Vec<usize>>,
    alike: Alike,
    asked: FxHashMap<TyId, Asked>,
    /// How many of [`HeldBy::any_may_hold`]'s types are walked.
    listed: usize,
}

/// The types that can hold a value of one asked about, among the first `upto` walked.
#[derive(Default)]
struct Asked {
    upto: usize,
    held: FxHashSet<usize>,
}

impl HeldBy {
    /// Can a value of type `t` hold one of a type [`related`] to `target` (itself, an element, a
    /// field, …; [`super::holds_by`])?
    pub(super) fn holds(&mut self, cx: &mut Ctx, t: TyId, target: TyId) -> bool {
        let at = self.walk(cx, t);
        self.found(cx, target).contains(&at)
    }

    /// May a value of one of `types`, the same list each time, hold one of `target`? No, for most:
    /// told without a look at each of them.
    pub(super) fn any_may_hold(&mut self, cx: &mut Ctx, types: &[TyId], target: TyId) -> bool {
        for &t in types.get(self.listed..).unwrap_or_default() {
            self.walk(cx, t);
        }
        self.listed = types.len();
        !self.found(cx, target).is_empty()
    }

    fn number(&mut self, t: TyId) -> usize {
        let next = self.types.len();
        let at = *self.at.entry(t).or_insert(next);
        if at == next {
            self.types.push(t);
            self.parts.push(vec![]);
            self.holders.push(vec![]);
        }
        at
    }

    /// Walks all that a `t` can hold; its number.
    fn walk(&mut self, cx: &mut Ctx, t: TyId) -> usize {
        let mut next = self.types.len();
        let at = self.number(t);
        while let Some(&x) = self.types.get(next) {
            for p in holders::held_parts(cx, x) {
                let p = self.number(p);
                self.parts[next].push(p);
                self.holders[p].push(next);
            }
            self.alike.add(cx, x, next);
            next += 1;
        }
        at
    }

    /// The types walked so far that can hold a `target`.
    fn found(&mut self, cx: &mut Ctx, target: TyId) -> &FxHashSet<usize> {
        let asked = self.asked.entry(target).or_default();
        let (from, upto) = (asked.upto, self.types.len());
        if from == upto {
            return &asked.held;
        }
        asked.upto = upto;
        let mut like = self.alike.like(cx, &self.types, from, target);
        if !asked.held.is_empty() {
            let held = &asked.held;
            like.extend((from..upto).filter(|&x| self.parts[x].iter().any(|p| held.contains(p))));
        }
        while let Some(x) = like.pop() {
            if asked.held.insert(x) {
                like.extend(&self.holders[x]);
            }
        }
        &asked.held
    }
}

/// Types by what the ones [`related`] to them share, for a caller that asks many types which those
/// are.
#[derive(Default)]
pub(super) struct Alike {
    keys: FxHashMap<Key, Vec<usize>>,
    keyed: Keyed,
}

impl Alike {
    pub(super) fn of(cx: &mut Ctx, types: &[TyId]) -> Alike {
        let mut out = Alike::default();
        for (n, &t) in types.iter().enumerate() {
            out.add(cx, t, n);
        }
        out
    }

    /// Adds `t`, number `n`: the numbers grow.
    fn add(&mut self, cx: &mut Ctx, t: TyId, n: usize) {
        for key in self.keyed.keys(cx, t) {
            self.keys.entry(key).or_default().push(n);
        }
    }

    /// The numbers from `from` on of the `types` added that are [`related`] to `target`.
    pub(super) fn like(
        &mut self,
        cx: &mut Ctx,
        types: &[TyId],
        from: usize,
        target: TyId,
    ) -> Vec<usize> {
        let mut like: Vec<usize> = (self.keyed.keys(cx, target).iter())
            .filter_map(|key| self.keys.get(key))
            .flat_map(|of| &of[of.partition_point(|&x| x < from)..])
            .copied()
            .collect();
        like.sort_unstable();
        like.dedup();
        like.retain(|&x| related(cx, types[x], target));
        like
    }
}

/// What two [`related`] types have one of in common: each way [`related`] takes two types for one
/// compares one of these, of the types or of what they are laid out as.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    /// The canonical type, of the type itself, without `readonly`, or with an extended object type
    /// as its base (`Ctx::same_layout`).
    Canon(TyId),
    /// [`alike::one_but_throws`].
    Shape(Shape),
}

type Twins = FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>;

#[derive(Default)]
struct Keyed {
    /// `Ctx::family_layout`'s: the twins with each extension's base, and what they erased.
    families: Option<(Twins, FxHashMap<TyId, TyId>)>,
}

impl Keyed {
    fn keys(&mut self, cx: &mut Ctx, t: TyId) -> FxHashSet<Key> {
        let mut keys = FxHashSet::default();
        for t in FxHashSet::from_iter([t, laid_out(cx, t)]) {
            keys.insert(Key::Shape(alike::shape(cx, t)));
            keys.insert(Key::Canon(cx.canon(t)));
            if !cx.readonly_twins.is_empty() {
                let plain = cx.without_readonly(t);
                keys.insert(Key::Canon(cx.canon(plain)));
            }
            if !cx.objects.layouts.families.is_empty() && cx.in_family(t) {
                let (twins, made) = self.families.get_or_insert_with(|| {
                    let mut twins = cx.readonly_twins.clone();
                    redirect_twins(&mut twins, &cx.objects.layouts.redirect);
                    (twins, FxHashMap::default())
                });
                let base = crate::readonly::erase_ty(&mut cx.ty, twins, made, t);
                keys.insert(Key::Canon(cx.canon(base)));
            }
        }
        keys
    }
}
