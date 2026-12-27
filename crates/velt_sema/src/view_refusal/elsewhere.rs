//! The fields an object of a type gets elsewhere than at the type it is cast to: through a cast to
//! another type (`(o as { b?: number }).b = 5`) or through the `any` itself (`o.b = 5`). A later cast
//! to a type that requires one is of an object that has it by then, though its own type names none:
//! the cast is a view, as a write through a copy would be lost (#7757).

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Known, Uses};
use crate::body::lazy_std::keeps_keys;
use crate::ctx::Ctx;
use crate::hir::TyId;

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

    /// May some object get a field `name` elsewhere than at the type it is cast to?
    pub(super) fn addable(&mut self, cx: &mut Ctx, name: &str, uses: &Uses) -> bool {
        uses.dynamic.iter().any(|n| n == name) && keeps_keys(cx)
            || !self.writing(cx, name, uses).is_empty()
    }

    /// May an object of type `s`, which lacks a field `name`, get one there?
    pub(super) fn added(&mut self, cx: &mut Ctx, s: TyId, name: &str, uses: &Uses) -> bool {
        if let Some(&added) = self.elsewhere.added.get(&s).and_then(|a| a.get(name)) {
            return added;
        }
        let dynamic = uses.dynamic.iter().any(|n| n == name);
        let added = cx.keeps_added(s)
            && (dynamic && keeps_keys(cx)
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
