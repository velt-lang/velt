//! What a program does with the types its conversions join, by type: asked once for every copy that
//! a view may see ([`super::view_spreads::copies_seen_through_views`]), so that a program with many
//! conversions doesn't compare each of them with all the others.

use rustc_hash::{FxHashMap, FxHashSet};

use super::view_spreads::{field_names, Uses};
use super::{compared, related, Copy, Seen};
use crate::ctx::Ctx;
use crate::hir::TyId;

type ByType<T> = FxHashMap<TyId, T>;

pub(super) struct Kin {
    /// Per type of a conversion, those related to it (`related`) of all the types here.
    kin: ByType<Vec<TyId>>,
    /// The conversions: those that are views, then the copies.
    all: Vec<(TyId, TyId)>,
    /// How many of `all` are views.
    views: usize,
    from: ByType<Vec<usize>>,
    to: ByType<Vec<usize>>,
    /// The types of the views.
    viewed: FxHashSet<TyId>,
    /// The program's writes of a field of a type, and those of no known type.
    writes: ByType<Vec<usize>>,
    pub untyped: Vec<usize>,
    /// The first look that prints, serializes or lists the keys of a value of a type itself, and
    /// the first identity test of a value that may be of one.
    shown: ByType<usize>,
    compared: ByType<usize>,
    built: FxHashSet<TyId>,
}

impl Kin {
    pub(super) fn new(
        cx: &mut Ctx,
        sure: &[(TyId, TyId)],
        copies: &[Copy],
        uses: &Uses<'_, '_>,
    ) -> Self {
        let copied = copies.iter().map(|c| (c.from, c.to));
        let mut k = Kin {
            kin: ByType::default(),
            all: sure.iter().copied().chain(copied).collect(),
            views: sure.len(),
            from: ByType::default(),
            to: ByType::default(),
            viewed: sure.iter().flat_map(|v| [v.0, v.1]).collect(),
            writes: ByType::default(),
            untyped: vec![],
            shown: ByType::default(),
            compared: ByType::default(),
            built: uses.built.iter().copied().collect(),
        };
        for (i, &(from, to)) in k.all.iter().enumerate() {
            k.from.entry(from).or_default().push(i);
            k.to.entry(to).or_default().push(i);
        }
        for (i, w) in uses.writes.iter().enumerate() {
            match w.ty {
                Some(t) => k.writes.entry(t).or_default().push(i),
                None => k.untyped.push(i),
            }
        }
        for (i, &(t, _, how)) in uses.looks.seen.iter().enumerate() {
            match how {
                Seen::Printed | Seen::Serialized | Seen::Keys => {
                    let t = cx.ty.core(t).unwrap_or(t);
                    k.shown.entry(t).or_insert(i);
                }
                Seen::Identity | Seen::Key => {
                    for m in compared(cx, t, &mut FxHashSet::default()) {
                        k.compared.entry(m).or_insert(i);
                    }
                }
                _ => {}
            }
        }
        k.relate(cx);
        k
    }

    /// Fills in `kin`: related types have the same field names.
    fn relate(&mut self, cx: &mut Ctx) {
        let joined: FxHashSet<TyId> = self.from.keys().chain(self.to.keys()).copied().collect();
        let mut all: FxHashSet<TyId> = joined.iter().chain(&self.built).copied().collect();
        all.extend(self.writes.keys());
        all.extend(self.shown.keys().chain(self.compared.keys()));
        let mut by_names: FxHashMap<Vec<String>, Vec<TyId>> = FxHashMap::default();
        for &t in &all {
            by_names.entry(field_names(cx, t)).or_default().push(t);
        }
        for &t in &joined {
            let same = by_names.get(&field_names(cx, t));
            let of: Vec<TyId> = (same.into_iter().flatten().copied())
                .filter(|&o| related(cx, o, t))
                .collect();
            self.kin.insert(t, of);
        }
    }

    /// What `by` has for the types related to `t`, a conversion's.
    fn at<'a, T>(&'a self, by: &'a ByType<T>, t: TyId) -> impl Iterator<Item = &'a T> {
        let kin = self.kin.get(&t).into_iter().flatten();
        kin.filter_map(|k| by.get(k))
    }

    /// The types an object of type `t` is seen as through the views, those the copies `may` be
    /// among them, and through those of these. `back`: also the types it is seen as where it is
    /// made a `t`, and their views.
    pub(super) fn seen_as(&self, t: TyId, may: &[bool], back: bool) -> Vec<TyId> {
        let mut met = FxHashSet::default();
        let (mut out, mut at) = (vec![t], 0);
        while at < out.len() {
            let t = out[at];
            at += 1;
            let on = self
                .at(&self.from, t)
                .flatten()
                .map(|&i| (i, self.all[i].1));
            let into = back.then(|| self.at(&self.to, t).flatten());
            let into = into.into_iter().flatten().map(|&i| (i, self.all[i].0));
            let next: Vec<(usize, TyId)> = on.chain(into).collect();
            for (i, next) in next {
                if (i < self.views || may[i - self.views]) && met.insert(i) {
                    out.push(next);
                }
            }
        }
        out.split_off(1)
    }

    /// Is `t` a type of a view?
    pub(super) fn of_view(&self, t: TyId) -> bool {
        let kin = self.kin.get(&t).into_iter().flatten();
        kin.into_iter().any(|k| self.viewed.contains(k))
    }

    /// Does the program write a literal of type `t`, or make a `t` by one of the copies `stays`?
    pub(super) fn made(&self, t: TyId, stays: &dyn Fn(usize) -> bool) -> bool {
        (self.kin.get(&t).into_iter().flatten()).any(|k| self.built.contains(k))
            || (self.at(&self.to, t).flatten())
                .any(|&i| i.checked_sub(self.views).is_some_and(stays))
    }

    /// The writes of a field of one of `types`, in the program's order.
    pub(super) fn writes(&self, types: &[TyId]) -> Vec<usize> {
        let of = |&t: &TyId| self.at(&self.writes, t).flatten().copied();
        let mut out: Vec<usize> = types.iter().flat_map(of).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The first look at a value of one of `types` itself that shows its fields.
    pub(super) fn shown(&self, types: &[TyId]) -> Option<usize> {
        (types.iter().flat_map(|&t| self.at(&self.shown, t)))
            .min()
            .copied()
    }

    /// The first identity test of a value that may be of one of `types`.
    pub(super) fn compared(&self, types: &[TyId]) -> Option<usize> {
        (types.iter().flat_map(|&t| self.at(&self.compared, t)))
            .min()
            .copied()
    }
}
