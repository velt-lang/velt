//! The views whose object is looked through as they are made. An object whose fields hold anything
//! may have a value there that the view's type doesn't allow (`{ row: x }` of an `x: any`, at
//! `{ row: Row }`). A read of the view finds it, past the `catch` around the cast. Where the program had
//! a copy instead, the cast converted each field and threw. So a pair that is a view only by one of
//! the rules noted here converts those fields too ([`ObjectViews::walked`], velt_vir `view_walk.rs`):
//! what a cast tells its `catch` stays the same. Any other view reads its object as it always did.
//!
//! [`ObjectViews::walked`]: crate::hir::ObjectViews::walked

use rustc_hash::{FxHashMap, FxHashSet};

use super::known::Pairs;
use super::Fit;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, TyId, TyKind};

type Pair = (TyId, TyId);

/// What a look at one pair notes of it and of the pairs within, and what came of all.
#[derive(Default)]
pub(super) struct Walked {
    /// The pairs that one of the rules made fit.
    ruled: FxHashSet<Pair>,
    /// The fields that may hold what the view's don't, by pair.
    unsure: FxHashMap<Pair, Vec<String>>,
    /// The fields that hold an object of a pair.
    held: Vec<(Pair, String, Pair)>,
    /// Writes are tested in this look ([`super::tested::Tested::on`]) by one of the rules.
    pub(super) tests: bool,
    /// The pairs that only one of the rules asks about.
    pub(super) asked: FxHashSet<Pair>,
    /// The accepted pairs that are views without them, and the others with their fields.
    plain: FxHashSet<Pair>,
    new: FxHashSet<Pair>,
    found: Vec<(TyId, TyId, String)>,
}

impl Walked {
    /// A look at a pair starts.
    pub(super) fn start(&mut self) {
        self.ruled.clear();
        self.unsure.clear();
        self.held.clear();
        self.tests = false;
    }

    /// One of the rules is why `pair` fits.
    pub(super) fn rule(&mut self, pair: Pair) {
        self.ruled.insert(pair);
    }

    pub(super) fn holds(&mut self, pair: Pair, name: &str, part: Pair) {
        self.held.push((pair, name.to_string(), part));
    }

    /// Those of `seen`, the pairs that fit with `top`, that are new are found. Is `top`?
    pub(super) fn end(&mut self, top: Pair, seen: &FxHashSet<Pair>) -> bool {
        if self.asked.contains(&top) {
            self.ruled.insert(top);
        }
        let mut new = std::mem::take(&mut self.ruled);
        new.retain(|p| seen.contains(p));
        self.held
            .retain(|(p, _, part)| seen.contains(p) && seen.contains(part));
        loop {
            let before = new.len();
            for (pair, _, part) in &self.held {
                if new.contains(part) {
                    new.insert(*pair);
                }
            }
            if new.len() == before {
                break;
            }
        }
        for pair in seen {
            if !new.contains(pair) {
                self.plain.insert(*pair);
                continue;
            }
            self.new.insert(*pair);
            let own = self.unsure.remove(pair).unwrap_or_default();
            self.found
                .extend(own.into_iter().map(|name| (pair.0, pair.1, name)));
        }
        for (pair, name, part) in self.held.drain(..) {
            if new.contains(&pair) && new.contains(&part) {
                self.found.push((pair.0, pair.1, name));
            }
        }
        new.contains(&top)
    }

    /// The fields to convert, once every pair is looked at.
    pub(super) fn all(mut self) -> Vec<(TyId, TyId, String)> {
        let plain = std::mem::take(&mut self.plain);
        crate::timings::say(|| {
            let new = self.new.difference(&plain).count();
            format!("views: {new} pairs only by a new rule")
        });
        self.found.retain(|(s, t, _)| !plain.contains(&(*s, *t)));
        self.found.sort_unstable();
        self.found.dedup();
        self.found
    }
}

impl Ctx<'_> {
    /// Notes what a read of field `name` of a view of `pair` may find: the object's is of type `have`.
    pub(super) fn note_unsure(
        &self,
        walked: &mut Walked,
        pair: Pair,
        (name, have, fit): (&str, TyId, &Fit),
    ) {
        let parts: &[Pair] = match fit {
            Fit::Checked(part) | Fit::Unwritten(part) => part.as_slice(),
            Fit::Wide(parts) => parts,
            _ => &[],
        };
        for &(h, w) in parts {
            walked.holds(pair, name, (self.view_core(h), self.view_core(w)));
        }
        let lacks = matches!(fit, Fit::Missing { required: true, .. });
        // (Not one that is only given room for what a view writes, `crate::deleted_props`: its value fits.)
        let views = &self.object_impls.views;
        let room = views.widened.iter().any(|n| n == name)
            && !views.own_anys.iter().any(|n| n == name)
            && self.dynamic(self.view_core(have)).is_some()
            && self.is_literal_shape(pair.0);
        if room {
            return;
        }
        let anything = !matches!(fit, Fit::Same) && self.dynamic(self.view_core(have)).is_some();
        if lacks || anything || matches!(fit, Fit::Wide(_)) {
            let names = walked.unsure.entry(pair).or_default();
            names.push(name.to_string());
        }
    }

    /// Is `t` the type of an object literal, by its fields alone?
    fn is_literal_shape(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Adt(d, _) => (self.adt(*d)).is_some_and(|a| a.kind == AdtKind::Anon),
            _ => false,
        }
    }

    /// Is `t` a `T | null | undefined`, of which one of the rules takes off both ([`Ctx::present`])?
    pub(super) fn both_nothings(&self, t: TyId) -> bool {
        self.present(t) != self.one_nothing_off(t)
    }

    /// `t` as what asks of views saw it before that rule: one of its nothings taken off.
    fn one_nothing_off(&self, t: TyId) -> TyId {
        match self.ty.opt_payload(t) {
            Some(inner) => inner,
            None => t,
        }
    }

    /// Notes object type `core`, that a value of type `t` is converted to, where only a rule says so.
    pub(crate) fn note_new_target(&mut self, t: TyId, core: TyId) {
        let before = self.one_nothing_off(t) == core;
        let views = &mut self.object_impls.views;
        if before {
            views.newly.retain(|n| *n != (None, core));
        } else if !(views.targets.contains(&core)
            || views.elements.contains(&core)
            || views.members.contains(&core)
            || views.given.iter().any(|g| g.0 == core))
        {
            views.newly.push((None, core));
        }
    }

    /// Those of `pairs` that only one of the rules asks about.
    pub(super) fn newly_asked(&self, pairs: &Pairs) -> FxHashSet<Pair> {
        let newly = self.object_impls.views.newly.iter().copied();
        let newly: FxHashSet<(Option<TyId>, TyId)> = newly.collect();
        let core = |p: &Pair| (self.view_core(p.0), self.view_core(p.1));
        let one = |p: &Pair| newly.contains(&(None, p.1)) || newly.contains(&(Some(p.0), p.1));
        pairs.iter().map(core).filter(one).collect()
    }
}
