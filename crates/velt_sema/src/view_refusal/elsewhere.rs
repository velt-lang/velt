//! The fields an object of a type gets elsewhere than at the type it is cast to: through a cast to
//! another type (`(o as { b?: number }).b = 5`) or through the `any` itself (`o.b = 5`). A later cast
//! to a type that requires one is of an object that has it by then, though its own type names none:
//! the cast is a view, as a write through a copy would be lost (#7757).
//!
//! Not where a copy says the same: of an object that got the field through a cast, and that nothing
//! sees any more once it is cast to that type (`crate::record_cast_views` unseen_objects.rs: what was
//! written before, the copy has too). One that gets it through the `any` can't keep it without a view.
//! And not of a record, whose casts have rules of their own (`crate::record_cast_views`).

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Known, Uses};
use crate::body::lazy_std::keeps_keys;
use crate::ctx::Ctx;
use crate::hir::TyId;
use crate::object_views::held_by_fields;

/// The types the program casts to, by the names of their fields, and what was found out of them.
#[derive(Default)]
pub(super) struct Elsewhere {
    named: FxHashMap<String, Vec<TyId>>,
    /// What the casts to each type are of ([`Ctx::cast_makes`]).
    casts_of: FxHashMap<TyId, Vec<Option<TyId>>>,
    /// The types of the objects of each interface, once asked.
    made: FxHashMap<TyId, FxHashSet<TyId>>,
    /// Those of a name that a write names, once asked.
    writing: FxHashMap<String, Vec<TyId>>,
    /// Whether an object of the type gets the field, once asked.
    added: FxHashMap<TyId, FxHashMap<String, bool>>,
    /// The types a cast converts what its object's fields hold to, once asked.
    held: Option<FxHashSet<TyId>>,
    /// Whether objects keep keys their type lacks ([`keeps_keys`]), once asked.
    keeps_keys: Option<bool>,
    /// [`Ctx::instantiated_view_targets`], once asked: each time a walk over the whole program.
    deferred: Option<Vec<TyId>>,
    /// Whether an object cast to the type may be seen again ([`Known::seen`]), once asked.
    seen: FxHashMap<TyId, bool>,
}

impl Ctx<'_> {
    /// Does a write through an `any` name a field `name` of whatever it holds?
    fn adds_through_any(&self, name: &str) -> bool {
        (self.object_impls.views.adding_writes.iter()).any(|n| n == name)
    }

    /// The object types that the views `pairs` give what is in a field their object has as `any`
    /// (`{ inner: any }` seen as `{ inner: Req }`), each once: no cast names them.
    pub(super) fn held_as_any(&mut self, pairs: &[(TyId, TyId)], known: &mut Known) -> Vec<TyId> {
        let mut out = vec![];
        for &(from, to) in pairs {
            let Some(want) = known.fields_of(self, to) else {
                continue;
            };
            let have = known.fields_of(self, from).unwrap_or_default();
            for (name, want, _) in &*want {
                // (What a record holds, or a field the object got, may be an `any` as well.)
                let typed = (have.iter().find(|h| h.0 == *name))
                    .is_some_and(|h| self.dynamic(self.view_core(h.1)).is_none());
                if typed {
                    continue;
                }
                // (The elements of an array and the values of a record are asked where any are,
                // `Views::elements`.)
                let core = self.view_core(*want);
                for m in self.union_members(core).unwrap_or_else(|| vec![core]) {
                    if self.view_object(m) && known.held_as_any.insert(m) {
                        out.push(m);
                    }
                }
            }
        }
        out
    }

    /// The pairs of object type `t` and those of `sources` that lack a field it requires and get it
    /// elsewhere: one with every field is among the parts of the view that holds it (wide.rs).
    pub(super) fn got_elsewhere(
        &mut self,
        sources: impl Iterator<Item = TyId>,
        t: TyId,
        (uses, known): (&Uses, &mut Known),
    ) -> Vec<(TyId, TyId)> {
        sources
            .filter(|&s| {
                self.lacks_field_of(s, t, known) == Some(true)
                    && self.gets_required(s, t, (uses, &mut *known))
            })
            .map(|s| (s, t))
            .collect()
    }
}

impl Known {
    /// The program casts to the types `casts`, of what `casts_of` says.
    pub(super) fn note_casts(
        &mut self,
        cx: &mut Ctx,
        casts: &[TyId],
        casts_of: &FxHashMap<TyId, Vec<Option<TyId>>>,
    ) {
        let mut named: FxHashMap<String, Vec<TyId>> = FxHashMap::default();
        let mut seen = FxHashSet::default();
        for &t in casts {
            let core = cx.view_core(t);
            if !seen.insert(core) {
                continue;
            }
            for f in self.fields_of(cx, core).iter().flat_map(|f| f.iter()) {
                named.entry(f.0.clone()).or_default().push(core);
            }
        }
        self.elsewhere = Elsewhere {
            named,
            casts_of: casts_of.clone(),
            ..Elsewhere::default()
        };
    }

    /// The types cast to at which the program writes a field `name`.
    fn writing(&mut self, cx: &mut Ctx, name: &str, uses: &Uses) -> Vec<TyId> {
        if let Some(found) = self.elsewhere.writing.get(name) {
            return found.clone();
        }
        let mut found = self.elsewhere.named.get(name).cloned().unwrap_or_default();
        found.retain(|&t| self.written(cx, t, &[name], uses));
        let known = &mut self.elsewhere.writing;
        known.insert(name.to_string(), found.clone());
        found
    }

    /// Does a write through an `any` add a field `name` to an object that lacks it?
    fn any_adds(&mut self, cx: &mut Ctx, name: &str) -> bool {
        cx.adds_through_any(name)
            && *(self.elsewhere.keeps_keys).get_or_insert_with(|| keeps_keys(cx))
    }

    /// May some object get a field `name` elsewhere than at the type it is cast to?
    pub(super) fn addable(&mut self, cx: &mut Ctx, name: &str, uses: &Uses) -> bool {
        self.any_adds(cx, name) || !self.writing(cx, name, uses).is_empty()
    }

    /// May an object of type `s`, which lacks a field `name`, get one there, so that a cast to `t` must be
    /// a view of it (module docs)?
    pub(super) fn added_for(
        &mut self,
        cx: &mut Ctx,
        (s, t): (TyId, TyId),
        name: &str,
        uses: &Uses,
    ) -> bool {
        self.added(cx, s, name, uses) && (self.any_adds(cx, name) || self.seen(cx, t, uses))
    }

    /// May the program see an object again that it casts to `t`? One that gets to `t` in another way than
    /// by a cast to it alone counts: as one of its union, or in a field of another object that is cast.
    /// Asked of each object type that lacks a field the cast's type requires.
    fn seen(&mut self, cx: &mut Ctx, t: TyId, uses: &Uses) -> bool {
        if let Some(&seen) = self.elsewhere.seen.get(&t) {
            return seen;
        }
        let deferred =
            (self.elsewhere.deferred.take()).unwrap_or_else(|| cx.instantiated_view_targets());
        let seen = self.find_seen(cx, t, &deferred, uses);
        self.elsewhere.deferred = Some(deferred);
        self.elsewhere.seen.insert(t, seen);
        seen
    }

    fn find_seen(&mut self, cx: &mut Ctx, t: TyId, deferred: &Vec<TyId>, uses: &Uses) -> bool {
        let views = &cx.object_impls.views;
        let others = [&views.members, &views.elements, deferred];
        if !views.targets.contains(&t)
            || others.iter().any(|o| o.contains(&t))
            || views.given.iter().any(|g| g.0 == t)
        {
            return true;
        }
        if self.elsewhere.held.is_none() {
            let mut targets = [&views.targets, &views.members, &views.elements, deferred]
                .map(|t| t.as_slice())
                .concat();
            targets.extend(views.given.iter().map(|g| g.0));
            self.elsewhere.held = Some(held_by_fields(cx, &targets));
        }
        if self.elsewhere.held.iter().any(|held| held.contains(&t)) {
            return true;
        }
        let found = cx.casts_unseen(t, &uses.by_name(), &mut self.tested.casts);
        found.seen || found.unseen.is_empty()
    }

    /// May an object of type `s`, which lacks a field `name`, get one there?
    pub(super) fn added(&mut self, cx: &mut Ctx, s: TyId, name: &str, uses: &Uses) -> bool {
        if let Some(&added) = self.elsewhere.added.get(&s).and_then(|a| a.get(name)) {
            return added;
        }
        let dynamic = cx.adds_through_any(name);
        let added = cx.view_record(s).is_none()
            && cx.keeps_added(s)
            && (self.any_adds(cx, name)
                || (self.writing(cx, name, uses).into_iter())
                    .any(|t| dynamic || self.adds_at(cx, (s, t), name, uses)));
        let known = self.elsewhere.added.entry(s).or_default();
        known.insert(name.to_string(), added);
        added
    }

    /// Does a write of `name` at type `t`, which has such a field, add it to an object of type `s` cast to
    /// `t`? Where `t` requires the field, only a cast whose value says that it is of such an object does
    /// ([`Ctx::adding_pair`]).
    fn adds_at(&mut self, cx: &mut Ctx, (s, t): (TyId, TyId), name: &str, uses: &Uses) -> bool {
        let fields = self.fields_of(cx, t);
        let requires = (fields.iter().flat_map(|f| f.iter())).any(|f| f.0 == name && !f.2);
        let known = &mut self.elsewhere;
        let mut of = known.casts_of.get(&t).cloned().unwrap_or_default();
        of.retain(|f| !requires || f.is_some());
        (!requires || !of.is_empty())
            && cx.cast_makes(s, &of, &mut known.made)
            && self.may_be_at(cx, s, t, uses)
    }

    /// Has an object of type `s` each field type `t` requires, but for those it may get?
    fn may_be_at(&mut self, cx: &mut Ctx, s: TyId, t: TyId, uses: &Uses) -> bool {
        let (Some(have), Some(want)) = (self.fields_of(cx, s), self.fields_of(cx, t)) else {
            return false;
        };
        let has = |n: &str| have.iter().any(|h| h.0 == n);
        (want.iter()).all(|w| w.2 || has(&w.0) || self.addable(cx, &w.0, uses))
    }
}
