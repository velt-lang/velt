//! The objects a type may view, found by the names of their fields (#7611). [`Ctx::accepted_views`]
//! asks of each type the program gives or casts an `any` to, and of each object type converted to one,
//! whether an object of the second is a view at the first. Most are not, as they lack a field the type
//! requires: with many types the look at every pair was most of a check. [`Index::fitting`] gives the
//! objects that pass this one test, in the order of the list; whatever else decides is asked of those.
//!
//! An object without a required field fits only where a write adds it ([`Ctx::adds_written`]): the
//! program writes it at that type or at another the object is cast to, or through an `any`, and the
//! object keeps such a key. One that is left out leaves no other trace in the look at the pairs either: a
//! conversion that would stop ([`Ctx::stops_otherwise`]) is of an object with every required field.

use rustc_hash::{FxHashMap, FxHashSet};

use super::known::Fields;
use super::{Known, Uses};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The object types converted to `any`, by the names of their fields.
#[derive(Default)]
pub(super) struct Index {
    /// Each, without its option.
    types: Vec<TyId>,
    /// Those of each type, without its option; of a generic class's also at its own type parameters.
    at: FxHashMap<TyId, Vec<usize>>,
    named: FxHashMap<String, Vec<usize>>,
    /// The records, whose entries may have any name.
    records: Vec<usize>,
    /// Those that keep a key their type lacks.
    keepers: Vec<usize>,
}

impl Index {
    pub(super) fn of(cx: &mut Ctx, sources: &[TyId], known: &mut Known) -> Index {
        let mut out = Index {
            types: sources.iter().map(|&s| cx.view_core(s)).collect(),
            ..Index::default()
        };
        for (i, &s) in sources.iter().enumerate() {
            let s = cx.view_core(s);
            out.at.entry(s).or_default().push(i);
            if let Some(class) = cx.at_own_params(s) {
                out.at.entry(class).or_default().push(i);
            }
            if cx.view_record(s).is_some() {
                out.records.push(i);
                continue;
            }
            for name in cx.names_of(s, known) {
                out.named.entry(name).or_default().push(i);
            }
            if cx.keeps_added(s) {
                out.keepers.push(i);
            }
        }
        out
    }

    /// Those that have each of the fields `names`, of which there is one at least.
    fn with(&self, names: &[&str]) -> Vec<usize> {
        let mut lists = vec![];
        for &n in names {
            match self.named.get(n) {
                Some(l) => lists.push(l),
                None => return vec![],
            }
        }
        lists.sort_unstable_by_key(|l| l.len());
        let Some((rarest, others)) = lists.split_first() else {
            return vec![];
        };
        let has = |i: &usize| others.iter().all(|l| l.binary_search(i).is_ok());
        rarest.iter().copied().filter(has).collect()
    }

    /// Those that keep a key their type lacks and have each of the fields `names` or may get it
    /// ([`Known::added`]).
    fn with_added(
        &self,
        cx: &mut Ctx,
        names: Vec<&str>,
        (uses, known): (&Uses, &mut Known),
    ) -> Vec<usize> {
        let (added, own): (Vec<&str>, Vec<&str>) =
            (names.into_iter()).partition(|n| known.addable(cx, n, uses));
        let mut out = match own.is_empty() {
            true => self.keepers.clone(),
            false => self.with(&own),
        };
        let has = |i: &usize, n: &str| {
            self.named
                .get(n)
                .is_some_and(|l| l.binary_search(i).is_ok())
        };
        out.retain(|i| {
            (own.is_empty() || self.keepers.binary_search(i).is_ok())
                && (added.iter()).all(|n| has(i, n) || known.added(cx, self.types[*i], n, uses))
        });
        out
    }

    /// Those that may be a view at object type `t`, in order: records, those with every field `t`
    /// requires (with any of its fields where it requires none), and those a write at `t` may add the
    /// others to.
    pub(super) fn fitting(
        &self,
        cx: &mut Ctx,
        t: TyId,
        (uses, known): (&Uses, &mut Known),
    ) -> Vec<usize> {
        let all = || (0..self.types.len()).collect();
        let t = cx.view_core(t);
        let Some(fields) = known.fields_of(cx, t).filter(|f| !f.is_empty()) else {
            return all();
        };
        let required = names(&fields, |f| !f.2);
        let mut out = self.records.clone();
        if required.is_empty() {
            // A conversion of any object to it may stop.
            if cx.object_impls.views.fills.contains(&t) {
                return all();
            }
            let names = names(&fields, |_| true);
            if known.written(cx, t, &names, uses) {
                out.extend(&self.keepers);
            } else {
                for &n in &names {
                    out.extend(self.with_added(cx, vec![n], (uses, known)));
                }
            }
            out.extend((names.iter()).flat_map(|&n| self.named.get(n).into_iter().flatten()));
        } else {
            out.extend(self.with(&required));
            let mut unwritten = required;
            unwritten.retain(|n| !known.written(cx, t, &[n], uses));
            out.extend(self.with_added(cx, unwritten, (uses, known)));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Those that may be a view a cast to object type `t` makes of values of the types `from`
    /// ([`Ctx::adding_pair`] tells which are): those with every field of `t`, or every one it requires, and
    /// those such a value may be.
    pub(super) fn cast(
        &self,
        cx: &mut Ctx,
        (t, from): (TyId, &[Option<TyId>]),
        made: &mut FxHashMap<TyId, FxHashSet<TyId>>,
        (uses, known): (&Uses, &mut Known),
    ) -> Vec<usize> {
        let core = cx.view_core(t);
        let fields = known.fields_of(cx, core).filter(|f| !f.is_empty());
        let (names, required) = match &fields {
            Some(fields) => (names(fields, |_| true), names(fields, |f| !f.2)),
            None => return self.fitting(cx, t, (uses, known)),
        };
        // One that lacks an optional field alone may be what a cast of any value is of.
        let any = from.is_empty() || from.contains(&None);
        if any && required.is_empty() {
            return self.fitting(cx, t, (uses, known));
        }
        let mut out = self.records.clone();
        out.extend(match required.is_empty() {
            true => self.with(&names),
            false => self.with(&required),
        });
        if any && !required.is_empty() {
            out.extend(self.with_added(cx, required, (uses, known)));
        }
        for &f in from.iter().flatten() {
            out.extend(self.at.get(&f).into_iter().flatten());
            if matches!(cx.ty.kind(f), TyKind::Dyn(..)) {
                let objects = cx.objects_of(f, made).iter();
                out.extend(objects.flat_map(|s| self.at.get(s).into_iter().flatten()));
                continue;
            }
            // One type once lowered has the same names.
            let names = cx.names_of(f, known);
            if names.is_empty() {
                return self.fitting(cx, t, (uses, known));
            }
            out.extend(self.with(&names.iter().map(String::as_str).collect::<Vec<_>>()));
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// The names of those of `fields` that `is` takes.
fn names(fields: &Fields, is: impl Fn(&(String, TyId, bool)) -> bool) -> Vec<&str> {
    let taken = fields.iter().filter(|f| is(f));
    taken.map(|f| f.0.as_str()).collect()
}

impl Ctx<'_> {
    /// The names of the fields of object type `t`, as a view sees them and as its values have them, and
    /// of a class's methods.
    fn names_of(&mut self, t: TyId, known: &mut Known) -> FxHashSet<String> {
        let fields = known.fields_of(self, t);
        let mut out: FxHashSet<String> = (fields.iter().flat_map(|f| f.iter()))
            .map(|f| f.0.clone())
            .collect();
        if let TyKind::Adt(d, _) = *self.ty.kind(t) {
            let own = self.adt(d).into_iter().flat_map(|a| &a.fields);
            out.extend(own.map(|f| f.name.clone()));
        }
        // A method of a class's instance meets a field of a function type (`Ctx::replaces_method`).
        if self.object_class(t) {
            out.extend(self.class_members(t).into_iter().map(|m| m.0));
        }
        out
    }
}
