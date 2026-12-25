//! What a program does with the types its conversions join, by type: asked once for every copy that
//! a view may see ([`super::view_spreads::copies_seen_through_views`]), so that a program with many
//! conversions doesn't compare each of them with all the others.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::view_spreads::{field_names, names, Uses};
use super::{compared, related, Copy, Seen};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, TyId, TyKind};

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
    /// The program's writes of a field of a type.
    writes: ByType<Vec<usize>>,
    /// The fields written of no known type (empty: a key known only at run time), with the first
    /// write through `any`.
    pub untyped: FxHashMap<String, Option<usize>>,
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
            untyped: FxHashMap::default(),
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
                None => {
                    let first = k.untyped.entry(w.name.clone()).or_default();
                    *first = first.or(w.dynamic.then_some(i));
                }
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
    /// among them, and through those of these.
    fn seen_as(&self, t: TyId, may: &[bool]) -> Vec<TyId> {
        let mut met = FxHashSet::default();
        let (mut out, mut at) = (vec![t], 0);
        while at < out.len() {
            let on: Vec<usize> = self.at(&self.from, out[at]).flatten().copied().collect();
            at += 1;
            for i in on {
                if self.is_view(i, may) && met.insert(i) {
                    out.push(self.all[i].1);
                }
            }
        }
        out.split_off(1)
    }

    fn is_view(&self, i: usize, may: &[bool]) -> bool {
        i.checked_sub(self.views).is_none_or(|c| may[c])
    }

    /// The types that views join, those the copies `may` be among them: per type, the number of
    /// its group, and the types of each group. An object of one type is seen as any other of its
    /// group, there or where it was made a value of the type.
    fn groups(&self, may: &[bool]) -> (ByType<usize>, Vec<Vec<TyId>>) {
        let mut of = ByType::default();
        let mut groups: Vec<Vec<TyId>> = vec![];
        for &t in self.kin.keys() {
            if of.contains_key(&t) {
                continue;
            }
            let (mut types, mut at) = (vec![t], 0);
            of.insert(t, groups.len());
            while at < types.len() {
                let t = types[at];
                at += 1;
                let on = self.at(&self.from, t).flatten();
                let joined = on.chain(self.at(&self.to, t).flatten());
                for &i in joined.filter(|&&i| self.is_view(i, may)) {
                    for next in [self.all[i].0, self.all[i].1] {
                        if let std::collections::hash_map::Entry::Vacant(e) = of.entry(next) {
                            e.insert(groups.len());
                            types.push(next);
                        }
                    }
                }
            }
            groups.push(types);
        }
        (of, groups)
    }

    /// Is `t` a type of a view?
    pub(super) fn of_view(&self, t: TyId) -> bool {
        let kin = self.kin.get(&t).into_iter().flatten();
        kin.into_iter().any(|k| self.viewed.contains(k))
    }

    /// Does the program write a literal of type `t`, or make a `t` by one of the copies `stays`?
    fn made(&self, t: TyId, stays: &dyn Fn(usize) -> bool) -> bool {
        (self.kin.get(&t).into_iter().flatten()).any(|k| self.built.contains(k))
            || (self.at(&self.to, t).flatten())
                .any(|&i| i.checked_sub(self.views).is_some_and(stays))
    }
}

/// What the program does with the values of some types, answered for all of them at once
/// ([`Kin::uses_of`]).
#[derive(Default)]
pub(super) struct UsesOf {
    types: Vec<TyId>,
    /// Is one of them a type of a view?
    pub of_view: bool,
    /// The fields each names.
    named: Names,
    /// Those of the types a literal or a copy that stays one makes.
    made: Names,
    /// The fields the program writes of one of them (empty: a key known only at run time), with the
    /// first write that isn't through `any`.
    writes: FxHashMap<String, Option<usize>>,
    /// [`Round::seen_as`]: the fields written of the type itself, which isn't among `types`.
    own: FxHashSet<String>,
    /// Asked once: may a look show a value of one of them, within others too?
    pub shows: OnceCell<bool>,
    /// The first look that shows the fields of a value of one of them, and the first identity test.
    pub shown: Option<usize>,
    pub compared: Option<usize>,
}

/// The fields some types name.
#[derive(Default)]
struct Names {
    /// How many object types there are of fields alone, and how many of them name each field.
    plain: usize,
    naming: FxHashMap<String, usize>,
    /// The others (classes, interfaces).
    others: Vec<TyId>,
}

impl Names {
    fn add(&mut self, cx: &Ctx, t: TyId) {
        let fields = match *cx.ty.kind(t) {
            TyKind::Adt(d, _) => (cx.adt(d))
                .filter(|a| a.kind == AdtKind::Anon && a.base.is_none() && a.methods.is_empty()),
            _ => None,
        };
        let Some(a) = fields else {
            self.others.push(t);
            return;
        };
        self.plain += 1;
        for f in &a.fields {
            *self.naming.entry(f.name.clone()).or_default() += 1;
        }
    }

    fn any_names(&self, cx: &mut Ctx, f: &str) -> bool {
        self.naming.contains_key(f) || self.others.iter().any(|&t| names(cx, t, f))
    }

    fn any_lacks(&self, cx: &mut Ctx, f: &str) -> bool {
        self.naming.get(f).copied().unwrap_or(0) < self.plain
            || self.others.iter().any(|&t| !names(cx, t, f))
    }
}

impl UsesOf {
    /// Does one of the types name field `f`?
    pub(super) fn names(&self, cx: &mut Ctx, f: &str) -> bool {
        self.named.any_names(cx, f)
    }

    /// Has an object the program makes of one of the types no field `f`?
    pub(super) fn made_without(&self, cx: &mut Ctx, f: &str) -> bool {
        self.made.any_lacks(cx, f)
    }

    /// Does the program write field `f` of one of the types, or of the type seen as them?
    pub(super) fn writes(&self, f: &str) -> bool {
        self.writes.contains_key(f) || self.own.contains(f)
    }

    /// The first such write that isn't through `any`.
    pub(super) fn typed_write(&self, f: &str) -> Option<usize> {
        self.writes.get(f).copied().flatten()
    }

    pub(super) fn types(&self) -> &[TyId] {
        &self.types
    }
}

/// The answers for the copies that `may` be views in one round.
pub(super) struct Round<'k> {
    kin: &'k Kin,
    may: &'k [bool],
    /// Per type, the group of types views join it to ([`Kin::groups`]).
    group_of: ByType<usize>,
    groups: Vec<Rc<UsesOf>>,
    seen_as: RefCell<ByType<Rc<UsesOf>>>,
}

impl Kin {
    pub(super) fn round<'k>(
        &'k self,
        cx: &mut Ctx,
        may: &'k [bool],
        (uses, flagged): (&Uses, &[bool]),
    ) -> Round<'k> {
        let (group_of, groups) = self.groups(may);
        let stays = |i: usize| !may[i] && !flagged[i];
        let groups = (groups.into_iter())
            .map(|types| Rc::new(self.uses_of(cx, types, uses, Some(&stays))))
            .collect();
        Round {
            kin: self,
            may,
            group_of,
            groups,
            seen_as: RefCell::default(),
        }
    }

    /// `stays`: also the types the program makes values of.
    fn uses_of(
        &self,
        cx: &mut Ctx,
        types: Vec<TyId>,
        uses: &Uses,
        stays: Option<&dyn Fn(usize) -> bool>,
    ) -> UsesOf {
        let mut u = UsesOf::default();
        for &t in &types {
            u.of_view |= self.of_view(t);
            u.named.add(cx, t);
            if stays.is_some_and(|s| self.made(t, s)) {
                u.made.add(cx, t);
            }
            for &i in self.at(&self.writes, t).flatten() {
                let w = &uses.writes[i];
                let first = u.writes.entry(w.name.clone()).or_default();
                if !w.dynamic && first.is_none_or(|f| i < f) {
                    *first = Some(i);
                }
            }
            let least = |a: Option<usize>, b: Option<usize>| a.into_iter().chain(b).min();
            u.shown = least(u.shown, self.at(&self.shown, t).min().copied());
            u.compared = least(u.compared, self.at(&self.compared, t).min().copied());
        }
        u.types = types;
        u
    }
}

impl Round<'_> {
    /// The types an object of type `t` is seen as through views.
    pub(super) fn seen_as(&self, cx: &mut Ctx, t: TyId, uses: &Uses) -> Rc<UsesOf> {
        if let Some(u) = self.seen_as.borrow().get(&t) {
            return u.clone();
        }
        let types = self.kin.seen_as(t, self.may);
        let mut u = self.kin.uses_of(cx, types, uses, None);
        u.own = (self.kin.at(&self.kin.writes, t).flatten())
            .map(|&i| uses.writes[i].name.clone())
            .collect();
        let u = Rc::new(u);
        self.seen_as.borrow_mut().insert(t, u.clone());
        u
    }

    /// `t` and the types views join it to: those an object of it is seen as, there or where it was
    /// made a `t`.
    pub(super) fn group(&self, t: TyId) -> Rc<UsesOf> {
        self.groups[self.group_of[&t]].clone()
    }
}
