//! The views whose object is looked through as they are made. An object whose fields hold anything
//! may have a value there that the view's type doesn't allow (`{ row: x }` of an `x: any`, at
//! `{ row: Row }`). A read of the view finds it, past the `catch` around the cast. Where the program had
//! a copy instead, the cast converted each field and threw. So a pair that is a view only by one of
//! the rules noted here converts those fields too ([`ObjectViews::walked`], velt_vir `any_view/walk.rs`):
//! what a cast tells its `catch` stays the same. Any other view reads its object as it always did.
//!
//! [`ObjectViews::walked`]: crate::hir::ObjectViews::walked

use rustc_hash::{FxHashMap, FxHashSet};

use super::known::Pairs;
use super::{Fit, Known, Uses};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, TyId, TyKind};

type Pair = (TyId, TyId);

/// The name of a field, and the kinds of values that pass there ([`ObjectViews::walked`]).
///
/// [`ObjectViews::walked`]: crate::hir::ObjectViews::walked
type Field = (String, u32);

/// What a look at one pair notes of it and of the pairs within, and what came of all.
#[derive(Default)]
pub(super) struct Walked {
    /// The pairs that one of the rules made fit.
    ruled: FxHashSet<Pair>,
    /// The fields that may hold what the view's don't, by pair.
    unsure: FxHashMap<Pair, Vec<Field>>,
    /// The fields that hold an object of a pair, by the place of their names in `names`: a look notes
    /// thousands of them, of which few are found.
    held: Vec<(Pair, (u32, u32), Pair)>,
    names: String,
    /// Writes are tested in this look ([`super::tested::Tested::on`]) by one of the rules.
    pub(super) tests: bool,
    /// The pairs that only one of the rules asks about.
    pub(super) asked: FxHashSet<Pair>,
    /// The accepted pairs that are views without them, and the others with their fields.
    plain: FxHashSet<Pair>,
    found: Vec<(TyId, TyId, Field)>,
}

impl Walked {
    /// A look at a pair starts.
    pub(super) fn start(&mut self) {
        self.ruled.clear();
        self.unsure.clear();
        self.held.clear();
        self.names.clear();
        self.tests = false;
    }

    /// One of the rules is why `pair` fits.
    pub(super) fn rule(&mut self, pair: Pair) {
        self.ruled.insert(pair);
    }

    pub(super) fn holds(&mut self, pair: Pair, name: &str, part: Pair) {
        let from = self.names.len() as u32;
        self.names.push_str(name);
        self.held
            .push((pair, (from, self.names.len() as u32), part));
    }

    /// Those of `seen`, the pairs that fit with `top`, that are new are found. Is `top`?
    pub(super) fn end(&mut self, top: Pair, seen: &FxHashSet<Pair>) -> bool {
        if self.asked.contains(&top) {
            self.ruled.insert(top);
        }
        let mut new = std::mem::take(&mut self.ruled);
        new.retain(|p| seen.contains(p));
        if new.is_empty() {
            self.held.clear();
            self.plain.extend(seen);
            return false;
        }
        self.held
            .retain(|(p, _, part)| seen.contains(p) && seen.contains(part));
        // Each pair that holds one, once.
        let mut holders: FxHashMap<Pair, Vec<Pair>> = FxHashMap::default();
        for (pair, _, part) in &self.held {
            holders.entry(*part).or_default().push(*pair);
        }
        let mut work: Vec<Pair> = new.iter().copied().collect();
        while let Some(part) = work.pop() {
            let of = holders.remove(&part).unwrap_or_default();
            work.extend(of.into_iter().filter(|pair| new.insert(*pair)));
        }
        for pair in seen {
            if !new.contains(pair) {
                self.plain.insert(*pair);
                continue;
            }
            let own = self.unsure.remove(pair).unwrap_or_default();
            self.found
                .extend(own.into_iter().map(|field| (pair.0, pair.1, field)));
        }
        for (pair, (from, to), part) in self.held.drain(..) {
            if new.contains(&pair) && new.contains(&part) {
                let name = self.names[from as usize..to as usize].to_string();
                self.found.push((pair.0, pair.1, (name, 0)));
            }
        }
        new.contains(&top)
    }

    /// The fields to convert, once every pair is looked at.
    pub(super) fn all(mut self) -> Vec<(TyId, TyId, Field)> {
        let plain = std::mem::take(&mut self.plain);
        self.found.retain(|(s, t, _)| !plain.contains(&(*s, *t)));
        self.found.sort_unstable();
        // One noted twice passes what either says.
        self.found.dedup_by(|b, a| {
            let same = (a.0, a.1, &a.2 .0) == (b.0, b.1, &b.2 .0);
            a.2 .1 |= if same { b.2 .1 } else { 0 };
            same
        });
        self.found
    }
}

impl Ctx<'_> {
    /// Notes what a read of field `name` of a view of `pair` may find: the object's is of type `have`.
    pub(super) fn note_unsure(
        &mut self,
        (uses, known): (&Uses, &mut Known),
        pair: Pair,
        (name, have, fit): (&str, TyId, &Fit),
    ) {
        let parts: &[Pair] = match fit {
            Fit::Checked(part) | Fit::Unwritten(part) => part.as_slice(),
            Fit::Wide(parts) => parts,
            _ => &[],
        };
        for &(h, w) in parts {
            known
                .walked
                .holds(pair, name, (self.view_core(h), self.view_core(w)));
        }
        let lacks = matches!(fit, Fit::Missing { required: true, .. });
        let anything = !matches!(fit, Fit::Same) && self.dynamic(self.view_core(have)).is_some();
        if lacks || anything || matches!(fit, Fit::Wide(_)) {
            let passes = match lacks {
                true => 0,
                false => self.written_kinds(pair, name, uses, known),
            };
            let names = known.walked.unsure.entry(pair).or_default();
            names.push((name.to_string(), passes));
        }
    }

    /// The kinds of values that the program leaves in field `name` of a view's object, a literal's that is
    /// given room for them (`crate::deleted_props`), through the other types it is seen at. A copy never
    /// had them.
    fn written_kinds(
        &mut self,
        (from, to): Pair,
        name: &str,
        uses: &Uses,
        known: &mut Known,
    ) -> u32 {
        let room = self.object_impls.views.widened.iter().any(|n| n == name);
        if !room || !self.is_literal_shape(from) {
            return 0;
        }
        let mut field = |cx: &mut Ctx, t: TyId| {
            let fields = known.fields_of(cx, t)?;
            fields.iter().find(|f| f.0 == name).map(|f| f.1)
        };
        let want = field(self, to);
        let mut deleted = self.object_impls.views.deleted.iter();
        let mut passes = u32::from(deleted.any(|d| d.1.is_empty() || d.1 == name));
        for w in uses.writes_of(name) {
            let Some(at) = w.at.filter(|&at| at != to && !w.delete) else {
                continue;
            };
            let value = w.value.filter(|&v| self.dynamic(v).is_none());
            let Some(t) = value.or_else(|| field(self, at)) else {
                continue;
            };
            let nothing = self.ty.nothing_of(t);
            passes |= u32::from(nothing.is_some_and(|n| n.has_undefined()));
            passes |= u32::from(nothing.is_some_and(|n| n.has_null())) << 1;
            if want.is_some_and(|w| self.one_type(self.view_core(t), self.view_core(w))) {
                continue;
            }
            let core = self.view_core(t);
            for m in self.union_members(core).unwrap_or_else(|| vec![core]) {
                let mut kinds = "undefined null boolean number string symbol function".split(' ');
                let kind = self.typeof_tag(m);
                passes |= 1 << kinds.position(|k| k == kind).unwrap_or(7);
            }
        }
        passes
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
