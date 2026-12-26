//! A view (`Ctx::field_views`, #4705, #4709) is one object at two types: the object's own, and
//! the type it was cast to through `unknown` or `any`. Which pairs of types may be such a view is
//! decided here, once every body is checked, by one list of what is known to work
//! ([`Ctx::accepted_views`]). A cast makes a view of an object of an accepted pair only; any
//! other conversion is what it is in a program without views.
//!
//! **The fields.** Each field of the view's type must be, a literal's getter counting as a field
//! of the type it returns:
//! - of the type of the object's;
//! - of an object type for an object type whose fields fit in turn, both or neither optional;
//! - an optional field of the type of the object's, which the object always has (`x?: T` of an
//!   `x: T`);
//! - of literals of the type of the object's (`"a" | "b"` for a `string`), or an array of them
//!   for its array, which no write names;
//! - of a generator type for a generator of the same values, whatever it throws: the generator
//!   itself, as in a cast of one (`throws/any_generators.rs`);
//! - a field the object lacks. A write to it is Node's new property: an object whose
//!   type can keep keys it doesn't declare (`crate::extra_keys::keeps`) gets it (#5791,
//!   [`Views::extended`](crate::object_view_demand::Views)); no write names one of another object,
//!   a class instance say. An object that has none of the type's fields is a view only where the
//!   program writes one of them, and one that lacks a field that isn't optional only where it
//!   writes that one (#5159);
//! - of a type that holds the object's among others, where a copy could be told from the object
//!   (view_refusal/wide.rs).
//!
//! A field of the object's type that a view can't write (`Ctx::view_writes`: one of a generic
//! function) is one no write names either. A write to a getter without a setter is a `TypeError`: none
//! may name one either, nor a class's `readonly` field. A view of a class instance or of a literal
//! with accessors goes through `any`, which doesn't delete such an object's properties yet, and
//! whose accessor calls end the process on an error: no delete may name a field of one, and no
//! accessor of one in the view's type may throw. A view converts itself to a string as the object
//! it views does (velt_sema `object_text.rs` `view_text`).
//!
//! Another field of another type is converted at each read: a write goes to a value nothing holds.
//!
//! **An array** (or a tuple) is viewed at a type whose fields it has, which is `length` alone (`xs
//! as { length: number }`): beside it only optional fields, which no write names ([`lists`]). So
//! is one in a field of the object viewed.
//!
//! The fields of a view of a record are its entries (`crate::record_cast_views`).
//! **The writes.** A write to a field of the same type works as in a program without views. A
//! write to one of the others must store a value of the object's own field's type
//! ([`Ctx::takes_write`]): `c.x = v`, or an interface's or a bound's setter. A write through a
//! key known only at run time (`c[k] = v` in a generic body), or through `any` where a value of
//! the view's type may have become one, has no such value, but a tag takes any (view_refusal/tested.rs).
//!
//! **Copied keys.** A spread of a view (`{ ...v }`, a rest pattern) copies the object's own keys,
//! those the view's type lacks into the hidden field of the new object (`crate::extra_keys`).
//! `Object.assign` from one copies the type's fields only: no pair whose object has fields the type
//! lacks is one where the program does that ([`Ctx::assigned_at`]). The writes that fill a spread's
//! new object (its optional fields, set once present) are no writes to a view: nothing else holds
//! that object yet. The readers of a whole object (`Object.keys`, `in`, `for...in`,
//! `JSON.stringify`, `structuredClone`, `console.log`) read a view's object itself.
//!
//! **Frozen objects.** A view's write goes to the object through `any`, which tests the mark of a
//! frozen object of an object type (`crate::freezable`). It doesn't see that an array, a class's
//! instance or an object of a generic type is frozen, so no pair holding one the program freezes is
//! a view ([`Ctx::may_hold_frozen`]).

use crate::units::asked::Question;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalDef, StmtKind, TyId, TyKind,
};
use crate::key_order::SPREAD_RESULT;
use crate::object_copies::holders::{Held, Holders};
use crate::visit_ref as visit;

mod added;
pub(crate) mod early;
pub(crate) mod early_fills;
mod frozen;
mod known;
mod lists;
mod only_read;
mod same_type;
mod strings;
mod tested;
mod wide;

use known::Known;

/// A write to a field of an object type, or to an interface's member of that name (no type).
struct Write {
    at: Option<TyId>,
    /// Empty: a key known only at run time, which may name any field.
    name: String,
    /// The type of the value stored, out of the option or the union it is wrapped in; `None`
    /// where it isn't known.
    value: Option<TyId>,
    /// `delete o.f`.
    delete: bool,
}

/// What the program's own code does that a view could tell from a copy.
#[derive(Default)]
struct Uses {
    writes: Vec<Write>,
    /// The names of the fields written through `any` (empty: any name).
    dynamic: Vec<String>,
    /// The names of all the fields written, whatever the type of the object is there: those above and
    /// those of a class's instance or an object with methods, whose own field always holds the value.
    names: FxHashSet<String>,
    /// The types converted to `any`.
    to_any: Vec<TyId>,
}

/// How a field of a view's type fits the object's field of that name (module docs).
pub(crate) enum Fit {
    /// One type: every write works as without views.
    Same,
    /// A type whose writes are checked (the two types, where both are object types).
    Checked(Option<(TyId, TyId)>),
    /// A getter without a setter, a `readonly` field (its part, as in `Checked`), or an optional
    /// field the object lacks and can't get, which no write may name.
    Unwritten(Option<(TyId, TyId)>),
    /// One type, but the object's field may be absent and the type's isn't: every write works, and a
    /// read of an absent one stops.
    Present,
    /// A field the object lacks, which a write adds. A `required` one fits only where there is one.
    Missing { required: bool },
    /// One type, which a view can't write yet ([`Ctx::view_writes`]): no write may name it.
    Read,
    /// A type that holds the object's among others (`string | number` or `unknown` for a
    /// `string`), whose writes are checked, with the object types within that must fit
    /// (view_refusal/wide.rs).
    Wide(Vec<(TyId, TyId)>),
}

/// Those of `found` that `assumed` lacks.
fn more_than(assumed: &[String], found: Vec<String>) -> Vec<String> {
    found.into_iter().filter(|f| !assumed.contains(f)).collect()
}

/// `assumed` with `more` ([`more_than`]), sorted, as `Ctx::may_gain_field` looks classes up. It only
/// grows: with a class of the round before given up for this one's, a class that comes back when it
/// isn't assumed, and goes when it is, would start a round each time without end. (No program is
/// known that does so: what a round assumes of a class hardly tells which views the next one has.)
fn grow(assumed: &mut Vec<String>, more: Vec<String>) {
    assumed.extend(more);
    assumed.sort_unstable();
}

/// `assumed` from the next round on.
fn assumed_now(assumed: &mut bool) -> ViewsFound {
    match std::mem::replace(assumed, true) {
        false => ViewsFound::More,
        true => ViewsFound::Again,
    }
}

/// What a round found of views ([`Ctx::views_changed`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ViewsFound {
    /// All of it was assumed: no round is needed for them.
    Assumed,
    /// More than was assumed, which the next round is.
    More,
    /// Nothing that wasn't assumed already, though the round didn't take it: the next one would
    /// find it again.
    Again,
}

impl Ctx<'_> {
    /// Once every body is checked: must the program be checked again, expecting views (a pair was
    /// accepted that the bodies weren't checked for), or with none (no pair was, or one an
    /// interface's getter reads was not)? Not asked of a round whose analysis stopped before the
    /// object copies' check ([`Ctx::copies_checked`]): the program's writes, which decide the
    /// views of generic casts (`Ctx::generic_cast_views`), aren't known there, and the round that
    /// follows it (its throws sets grew) decides. A check by units stopped so in the round that
    /// first expected views and refused them for good.
    ///
    /// A program may need several such rounds: what one assumes (a class that keeps an added field,
    /// a write that throws) changes the bodies, in which the next finds another class or write.
    pub(crate) fn views_changed(
        &mut self,
        assumed: &mut crate::body::lazy_std::Assumed,
    ) -> ViewsFound {
        let views = &self.object_impls.views;
        if !self.copies_checked || views.refused || !views.expected && !views.asked() {
            return ViewsFound::Assumed;
        }
        let (accepted, all, extended) = self.accepted_views();
        // The hooks that keep an added key are demanded in a round that knows of one.
        let extends = !extended.is_empty() && !self.object_impls.views.extends;
        // `extends` may be on for a write that names its object, before a class is found.
        let classes = crate::extra_keys::added_classes(self, &extended);
        let classes = more_than(&assumed.added_classes, classes);
        let tests = more_than(&assumed.view_tests, self.tested_writes());
        let late = extends || !classes.is_empty();
        self.object_impls.views.accepted = accepted;
        self.object_impls.views.extended = extended;
        let any = !self.object_impls.views.accepted.is_empty();
        if self.object_impls.views.expected && !(any && all) {
            return assumed_now(&mut assumed.no_views);
        }
        if any && all && (late || !tests.is_empty() || !self.object_impls.views.expected) {
            let mut more = !classes.is_empty() || !tests.is_empty();
            more |= !std::mem::replace(&mut assumed.views, true);
            more |= late && !std::mem::replace(&mut assumed.view_extends, true);
            grow(&mut assumed.added_classes, classes);
            grow(&mut assumed.view_tests, tests);
            return match more {
                true => ViewsFound::More,
                false => ViewsFound::Again,
            };
        }
        if !any && self.added_keys.hoped_view {
            return assumed_now(&mut assumed.no_views);
        }
        if !all {
            // The bodies weren't checked for the others either.
            self.object_impls.views.accepted.clear();
            self.object_impls.views.extended.clear();
            self.object_impls.views.tested.clear();
        }
        ViewsFound::Assumed
    }

    /// Once the views are known ([`Self::views_changed`]): must the program be checked again without
    /// the member slots only [`Views::fills`] gave it? Not where anything else gives them
    /// (`EarlyFills::members_asked`): the next round would be this one again. What std's code asks for
    /// doesn't count, as the slots themselves make more of it live.
    /// Skipping it assumes nothing (`no_fills` stays off), so every later round asks again: one that
    /// something else starts, in which nothing else gives the slots any more, is followed by the
    /// round without them.
    ///
    /// [`Views::fills`]: crate::object_view_demand::Views::fills
    pub(crate) fn fills_stopped(&self, assumed: &mut crate::body::lazy_std::Assumed) -> bool {
        let stopped = self.object_impls.views.stopped;
        if self.fills_early.taken() {
            // They stop in this round already. An answer that didn't hold is asked for at the end
            // from the next round on.
            assumed.no_fills |= stopped;
            assumed.fills_late |= !stopped;
            return !stopped;
        }
        let stopped = stopped && !assumed.no_fills && !self.fills_early.members_asked;
        assumed.no_fills |= stopped;
        stopped
    }

    /// The pairs (object type, view type) a cast may make a view of: those of the types cast to
    /// and the object types converted to `any`, those the getters read, and those of their
    /// object fields. Whether every pair a getter reads is one. And the object types that get a
    /// field through one ([`Ctx::extended_by`]).
    fn accepted_views(&mut self) -> (Vec<(TyId, TyId)>, bool, Vec<TyId>) {
        self.object_impls.views.stopped = false;
        self.leave_read_only();
        let mut casts = self.object_impls.views.targets.clone();
        let sites = self.list_sites(&casts);
        let deferred = self.instantiated_view_targets();
        // A type whose values are only read keeps copies of the arrays in them (only_read.rs),
        // unless one is also made where that isn't looked at.
        let views = &self.object_impls.views;
        let copied = |t: TyId| {
            sites.only_read(t)
                && !(deferred.contains(&t)
                    || views.members.contains(&t)
                    || views.elements.contains(&t))
        };
        let copied: FxHashSet<TyId> = casts.iter().copied().filter(|&t| copied(t)).collect();
        casts.extend(deferred.iter().copied());
        casts.retain(|&t| !self.declared_by_std(t));
        let getters = self.object_impls.views.pairs.clone();
        let mut pairs: Vec<(TyId, TyId)> = getters.clone();
        let views = &self.object_impls.views;
        let given = !views.given.is_empty();
        let mut sources = vec![];
        // Those that lack a required field, of an object no such cast is of: no view.
        let mut unmade: FxHashSet<(TyId, TyId)> = FxHashSet::default();
        if given || !(casts.is_empty() && views.members.is_empty() && views.elements.is_empty()) {
            sources = self.view_sources();
            // What the program's casts to each type are of.
            let mut from: FxHashMap<TyId, Vec<Option<TyId>>> = FxHashMap::default();
            for (f, t) in self.object_impls.views.casts_from.clone() {
                from.entry(t).or_default().push(f);
            }
            for t in deferred {
                from.entry(t).or_default().push(None);
            }
            let mut made = FxHashMap::default();
            for &t in &casts {
                let from = from.get(&t).map_or(&[][..], Vec::as_slice);
                for &s in &sources {
                    match self.adding_pair((s, t), from, &mut made) {
                        Some(false) => continue,
                        Some(true) => _ = unmade.insert((s, t)),
                        None => {}
                    }
                    pairs.push((s, t));
                }
            }
            pairs.extend(self.member_pairs(&sources));
            pairs.extend(self.element_pairs(&sources));
        }
        pairs.extend(self.list_pairs(&casts, &sites));
        // The casts the program writes, whatever the object lacks.
        let mut cast = self.record_casts();
        cast.extend(self.generic_cast_views());
        cast.iter().for_each(|p| _ = unmade.remove(p));
        pairs.extend(cast);
        pairs.retain(|&(s, _)| self.view_record(s).is_some() || !self.declared_by_std(s));
        if pairs.is_empty() && !given {
            return (vec![], true, vec![]);
        }
        let uses = self.view_uses();
        let mut known = Known {
            frozen: Holders::default(),
            dynamic: Held::of(&uses.to_any),
            told: Holders::default(),
            sources: None,
            lists: None,
            fields: FxHashMap::default(),
            tested: Default::default(),
        };
        sources.retain(|&s| !self.declared_by_std(s));
        pairs.extend(self.given_pairs(&sources, &mut |cx, t| known.dynamic.has(cx, t)));
        let mut found: FxHashSet<(TyId, TyId)> = FxHashSet::default();
        let mut out: Vec<(TyId, TyId)> = vec![];
        let mut all = true;
        for (i, (s, t)) in pairs.into_iter().enumerate() {
            let (s, t) = (self.view_core(s), self.view_core(t));
            let getter = i < getters.len();
            if s == t || found.contains(&(s, t)) || !getter && self.one_type(s, t) {
                continue;
            }
            if getter && self.setter_stores(s, t, &uses) {
                all = false;
                continue;
            }
            let mut seen = FxHashSet::default();
            let array = self.is_list(s);
            let record = self.view_record(s).is_some();
            let from = record
                || array
                || self.view_object(s)
                || self.literal_struct(s)
                || self.view_class(s);
            let may = from
                && self.view_object(t)
                && !unmade.contains(&(s, t))
                && !self.may_hold_frozen(s, &mut known)
                && !self.may_hold_frozen(t, &mut known);
            let mut fits = may && self.views_as(s, t, (&uses, &mut known, false), &mut seen);
            // With fields of wider types where a copy could be told from the object.
            if may && !fits && !getter && !record && self.cast_told(s, t, &mut known) {
                seen.clear();
                known.tested.on = self.stops_otherwise(s, t);
                fits = self.views_as(s, t, (&uses, &mut known, true), &mut seen);
            }
            known.tested.end(fits);
            // An object with an array in a field, whose copy says the same.
            fits &= !(copied.contains(&t) && !array && seen.iter().any(|p| self.is_list(p.0)));
            if fits {
                let mut seen: Vec<_> = seen.into_iter().collect();
                seen.sort_unstable();
                out.extend(seen.into_iter().filter(|p| found.insert(*p)));
            } else {
                all &= !getter;
                if self.stops_otherwise(s, t) {
                    self.object_impls.views.stopped |= self.cast_told(s, t, &mut known);
                }
            }
        }
        let extended = self.extended_by(&out, &uses, &mut known);
        self.object_impls.views.tested = known.tested.found;
        (out, all, extended)
    }

    /// May an object of type `from` be a view at `to` (module docs), with fields of wider types
    /// (`wide`)? `seen`: the pairs found to fit on the way (recursive types: one met again is taken
    /// to).
    fn views_as(
        &mut self,
        from: TyId,
        to: TyId,
        (uses, known, wide): (&Uses, &mut Known, bool),
        seen: &mut FxHashSet<(TyId, TyId)>,
    ) -> bool {
        let (from, to) = (self.view_core(from), self.view_core(to));
        if !seen.insert((from, to)) {
            return true;
        }
        let Some(fits) = self.view_fits(from, to, (&mut *known, wide)) else {
            return false;
        };
        let names: Vec<&str> = fits.iter().map(|f| f.0.as_str()).collect();
        let held = known.fields_of(self, from).unwrap_or_default();
        if !self.adds_written(&fits, to, uses) {
            return false;
        }
        // `Object.assign` lists the type's fields, where Node lists the object's own keys; and
        // neither it nor a spread lists an array's indices.
        let record = self.view_record(from);
        let array = self.is_list(from);
        // Of a record they would list the type's fields.
        let listed = array || record.is_some();
        let more = held.iter().any(|f| !names.contains(&f.0.as_str()));
        if (listed || more) && self.assigned_at(to) || listed && self.spread_at(to) {
            return false;
        }
        let (mut parts, mut dynamic) = (vec![], None);
        // Nothing deletes a property of a class instance or of a literal with accessors
        // through `any` yet.
        let undeletable = array || self.view_class(from) || self.literal_struct(from);
        for (name, have, fit) in &fits {
            // One a view added is kept beside the object's own (`crate::extra_keys`).
            let own = undeletable && !matches!(fit, Fit::Missing { .. });
            if own
                && (uses.writes.iter()).any(|w| w.delete && (w.name.is_empty() || w.name == *name))
            {
                return false;
            }
            let part = match fit {
                // Nothing deletes a dynamic field through `any` yet.
                Fit::Same if self.dynamic(self.view_core(*have)).is_some() => {
                    if uses.writes.iter().any(|w| w.delete && w.name == *name) {
                        return false;
                    }
                    continue;
                }
                Fit::Same | Fit::Missing { .. } => continue,
                Fit::Read | Fit::Present => &[][..],
                Fit::Checked(part) | Fit::Unwritten(part) => part.as_slice(),
                Fit::Wide(parts) => parts,
            };
            let hit = |n: &str| n.is_empty() || n == name;
            // An optional field can be deleted, unlike one that is always there and may hold
            // `undefined`; of one the object lacks (`None`) a `delete` does nothing.
            let optional = held.iter().find(|f| f.0 == *name).map(|f| f.2);
            let tag = record.is_none() && self.literal_of(to, name, (*have, fit));
            for w in uses.writes.iter().filter(|w| hit(&w.name)) {
                let here = match w.at {
                    None => true,
                    Some(t) if t == to => true,
                    Some(t) => (known.fields_of(self, t)).is_some_and(|fs| {
                        fs.iter().all(|f| names.contains(&f.0.as_str()))
                            && (record.is_none() || self.seen_as(to, &fs, name))
                    }),
                };
                // The object may have the field always, which can't be deleted then.
                let never = matches!(fit, Fit::Unwritten(_) | Fit::Read)
                    || w.delete && optional != Some(true) && matches!(fit, Fit::Wide(_));
                let absent = optional.is_none() || optional == Some(true) && !never;
                if w.delete && record.is_none() && absent {
                    continue;
                }
                let takes = match (record, w.value) {
                    // Of a type unknown here (`x[k] = v` in a generic body): one of the view's
                    // fields', each of which the record holds as it is.
                    (Some(_), None) => true,
                    (Some(of), Some(v)) => self.record_holds(of, v, w.delete),
                    (None, v) => v.is_some_and(|v| self.takes_write(*have, v)),
                };
                let fits = !never && takes;
                // (A record's writes stop on their own: `record_cast_views`.)
                let tested =
                    here && record.is_none() && !never && !fits && !self.takes_symbol(*have);
                if tested && known.tested.takes(w, (from, to), name) {
                    continue;
                }
                // A tag's, of a value the object's own field can't hold, stops where it is made.
                if here && !fits && !(tag && !w.delete && w.at != Some(to)) {
                    return false;
                }
            }
            // A field that holds anything takes what is written through `any`.
            let takes_all = matches!(fit, Fit::Present)
                || matches!(fit, Fit::Wide(_)) && self.dynamic(self.view_core(*have)).is_some();
            let through_any = uses.dynamic.iter().any(|n| hit(n));
            // A record takes it by its own check.
            if tag && uses.names.iter().any(|n| hit(n))
                || self.computed_tag(from, to, (name, *have))
            {
                known.tested.note((from, to), name);
            }
            if !tag
                && record.is_none()
                && !takes_all
                && through_any
                && *dynamic.get_or_insert_with(|| known.dynamic.has(self, to))
            {
                return false;
            }
            parts.extend(part);
        }
        (parts.into_iter()).all(|(h, w)| self.views_as(h, w, (uses, known, wide), seen))
    }

    /// The fields of `to` with the object's types of them and how each fits; `None` where one
    /// doesn't. `wide`: with fields of wider types.
    fn view_fits(
        &mut self,
        from: TyId,
        to: TyId,
        (known, wide): (&mut Known, bool),
    ) -> Option<Vec<(String, TyId, Fit)>> {
        if let Some(v) = self.view_record(from) {
            return self.record_fits(v, to);
        }
        let (have, want) = (known.fields_of(self, from)?, known.fields_of(self, to)?);
        let (mut out, mut shared) = (vec![], false);
        for (name, w, optional) in want.iter().cloned() {
            let (h, fit) = match have.iter().find(|h| h.0 == name) {
                Some(&(_, h, o)) => {
                    shared = true;
                    if self.accessor_throws(from, &name) {
                        return None;
                    }
                    let unwritten =
                        self.getter_alone(from, &name) || self.readonly_field(from, &name);
                    let fit = match self.view_fit((h, o), (w, optional)) {
                        Some(fit) => fit,
                        None if wide && (optional || !o) => Fit::Wide(self.wide_fit(h, w, known)?),
                        None if wide => self.present_fit(h, w, known)?,
                        None => Fit::Wide(self.open_lists(h, w, known)?),
                    };
                    let fit = match fit {
                        Fit::Same | Fit::Present if unwritten => Fit::Unwritten(None),
                        Fit::Checked(p) if unwritten => Fit::Unwritten(p),
                        Fit::Wide(p) if unwritten && p.is_empty() => Fit::Unwritten(None),
                        Fit::Wide(_) if unwritten => return None,
                        fit => fit,
                    };
                    (h, fit)
                }
                None => match self.missing_fit(from, w, !optional) {
                    Fit::Unwritten(_) if !optional => return None,
                    fit => (w, fit),
                },
            };
            shared |= matches!(fit, Fit::Missing { .. });
            out.push((name, h, fit));
        }
        shared.then_some(out)
    }

    /// How a view's field of type `want` fits the object's, of type `have`, if it does.
    /// Each with whether it is optional: a field that always is there can't be deleted.
    fn view_fit(&mut self, (have, ho): (TyId, bool), (want, wo): (TyId, bool)) -> Option<Fit> {
        if self.one_type(have, want) {
            return (ho == wo).then_some(match self.view_writes(have) {
                true => Fit::Same,
                false => Fit::Read,
            });
        }
        let (h, w) = (self.view_core(have), self.view_core(want));
        // An array at a type that has its `length`: a view of it in turn, also where the view's
        // field may be `null` or `undefined` and the object's never is.
        if self.is_list(h) && self.list_view_type(w).is_some() {
            let fits = self.nothings_fit(have, want) && (wo || !ho);
            return fits.then_some(Fit::Checked(Some((h, w))));
        }
        let optional = match (h != have, w != want) {
            (false, false) => false,
            (true, true) if ho == wo && self.ty.nothing_of(have) == self.ty.nothing_of(want) => {
                false
            }
            (false, true) if wo && !ho && self.undefined_option(want) => true,
            _ => return None,
        };
        // Each value of the view's type is one of the object's: `"a" | "b"` of a `string`. So is a
        // generator, whatever it throws.
        if self.holds_literals_of(h, w) || self.one_generator(h, w) {
            return Some(match self.view_writes(have) {
                true => Fit::Checked(None),
                false => Fit::Read,
            });
        }
        // An array of them is a view of the object's array: read, not replaced by another.
        if let (&TyKind::Array(h), &TyKind::Array(w)) = (self.ty.kind(h), self.ty.kind(w)) {
            if self.holds_literals_of(h, w) {
                return Some(Fit::Unwritten(None));
            }
        }
        if self.one_type(h, w) {
            return optional.then_some(match self.view_writes(have) {
                true => Fit::Checked(None),
                false => Fit::Read,
            });
        }
        let h = match self.view_object(h) || self.view_class(h) {
            true => h,
            false => self.literal_object(h)?,
        };
        (self.view_object(w)).then_some(Fit::Checked(Some((h, w))))
    }

    /// Is `t` a `T | undefined` (an optional field's type), `T` no `null` either?
    fn undefined_option(&self, t: TyId) -> bool {
        self.ty.nothing_of(t) == Some(crate::hir::Nothing::Undefined)
            && self.ty.nothing_of(self.view_core(t)).is_none()
    }

    /// `t` without its option.
    fn view_core(&self, t: TyId) -> TyId {
        self.ty.opt_payload(t).unwrap_or(t)
    }

    /// Does the program store a value that may be of type `to`, which an object's field of type
    /// `from` can't hold as it is, into a field of an interface, whose object's field it may be?
    fn setter_stores(&mut self, from: TyId, to: TyId, uses: &Uses) -> bool {
        // The fields the getters read that the source assigns: other setter calls are those of
        // the accessors made for implementations.
        let mut fields = self.object_impls.views.fields.clone();
        let noted = &self.object_impls.views.writes;
        fields.retain(|f| {
            noted
                .iter()
                .any(|(at, n, any)| at.is_none() && !any && n == f)
        });
        let stores = |w: &&Write| w.at.is_none() && fields.contains(&w.name);
        uses.writes.iter().filter(stores).any(|w| match w.value {
            Some(v) if !self.has_type_params(v) => {
                let v = self.view_core(v);
                self.one_type(v, to) && !self.one_type(v, from)
            }
            Some(_) => true,
            None => false,
        })
    }

    /// The fields of object type `t`, its type arguments put in, and which are optional.
    pub(crate) fn view_fields(&mut self, t: TyId) -> Option<Vec<(String, TyId, bool)>> {
        if self.is_list(t) {
            return Some(vec![(lists::LENGTH.to_string(), self.ty.f64, false)]);
        }
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        if self.literal_structs.contains(&d) {
            return self.literal_fields(d, &args);
        }
        if self.view_class(t) {
            return Some(self.class_fields(t));
        }
        if !self.is_object_type(t) {
            return None;
        }
        let fields = &self.adt(d)?.fields;
        let fields: Vec<_> = (fields.iter())
            .map(|f| (f.name.clone(), f.ty, f.optional))
            .collect();
        Some(
            fields
                .into_iter()
                .map(|(n, f, o)| (n, self.subst(f, &args), o))
                .collect(),
        )
    }

    /// What the program's own code does (module docs).
    fn view_uses(&mut self) -> Uses {
        let mut out = Uses::default();
        if self.object_impls.views.writes.iter().any(|w| w.2) {
            // The setters made for an implementation convert a value through an `any` nothing sees.
            let setters = self.object_impls.assign_setters.clone();
            out.to_any = crate::any_iface_sites::held_types_but(self, &setters);
        }
        // The writes that fill a spread's new object (`spread_posts.rs`): no view is it.
        let mut fresh: FxHashSet<(Option<TyId>, String)> = FxHashSet::default();
        let mut scan = |e: &Expr, locals: &[LocalDef]| match self.field_write(e, locals) {
            Some(Ok(w)) => {
                out.names.insert(w.name.clone());
                if w.at.is_none_or(|t| self.is_object_type(t)) {
                    out.writes.push(w);
                }
            }
            Some(Err(w)) => {
                fresh.insert((w.at, w.name));
            }
            None => {}
        };
        // None of std's unit: reading a definition of it decodes it.
        for d in self.defs_past_std_unit(Question::Pass) {
            if std_def(self, d) {
                continue;
            }
            match self.defs.get(d.0 as usize).and_then(|d| d.as_ref()) {
                Some(Def::Fn(f)) => visit::exprs(&f.body.block, &mut |e| scan(e, &f.body.locals)),
                Some(Def::Global(g)) => visit::exprs_in(&g.init, &mut |e| scan(e, &[])),
                _ => {}
            }
        }
        for d in self.defs_past_std_unit(Question::Pass) {
            if std_def(self, d) {
                continue;
            }
            match &self.info[d.0 as usize] {
                DefInfo::Global(g) => {
                    if let Some(init) = &g.init {
                        visit::exprs_in(init, &mut |e| scan(e, &[]));
                    }
                }
                DefInfo::Adt(a) => {
                    for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        visit::exprs_in(e, &mut |e| scan(e, &[]));
                    }
                }
                _ => {}
            }
        }
        let mut known: FxHashSet<String> = out.writes.iter().map(|w| w.name.clone()).collect();
        for (at, name, dynamic) in &self.object_impls.views.writes {
            if *dynamic || !fresh.contains(&(*at, name.clone())) {
                out.names.insert(name.clone());
            }
            if *dynamic {
                if !out.dynamic.contains(name) {
                    out.dynamic.push(name.clone());
                }
            } else if !fresh.contains(&(*at, name.clone())) && known.insert(name.clone()) {
                // Noted as a write, in a form the scan doesn't read.
                out.writes.push(Write {
                    at: *at,
                    name: name.clone(),
                    value: None,
                    delete: false,
                });
            }
        }
        out
    }

    /// The write `e` makes, if it is one; `Err` for one that fills the new object of a spread
    /// (`{ ...r }`, a local of `locals`), which nothing else holds yet (`spread_posts.rs`).
    fn field_write(&self, e: &Expr, locals: &[LocalDef]) -> Option<Result<Write, Write>> {
        let back = || self.object_impls.views.write_backs.contains(&e.span);
        let (place, value) = match &e.kind {
            E::Call { .. } if back() => return None,
            E::Assign { place, value } => (place, stored(value)),
            E::CompoundAssign { place, .. } => (place, place.ty),
            E::Call {
                callee: Callee::Dyn { slot, .. },
                args,
            } => {
                let TyKind::Dyn(i, _) = self.ty.kind(args.first()?.ty) else {
                    return None;
                };
                return self.setter_write(*i, *slot, args).map(Ok);
            }
            E::Call {
                callee: Callee::ParamMethod { iface, slot, .. },
                args,
            } => return self.setter_write(*iface, *slot, args).map(Ok),
            _ => return None,
        };
        let mut place = &**place;
        while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) =
            &place.kind
        {
            place = x;
        }
        let E::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let mut t = base.ty;
        while let Some(inner) = match self.ty.kind(t) {
            TyKind::Option(inner, _) | TyKind::Shared(inner) => Some(*inner),
            _ => None,
        } {
            t = inner;
        }
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return None;
        };
        let name = self.adt(*d)?.fields.get(*index as usize)?.name.clone();
        let w = Write {
            at: Some(t),
            name,
            value: Some(value),
            delete: matches!(&e.kind, E::Assign { value, .. } if absent(value)),
        };
        let spread = matches!(&base.kind, E::Local(l, _)
            if locals.get(l.0 as usize).is_some_and(|l| l.name == SPREAD_RESULT));
        Some(if spread { Err(w) } else { Ok(w) })
    }

    /// A call of slot `slot` of interface `iface`: a write where it is a setter.
    fn setter_write(&self, iface: DefId, slot: u32, args: &[Expr]) -> Option<Write> {
        let (i, slot) = (self.iface(iface)?, slot as usize);
        let name = match i.methods.get(slot) {
            Some(m) => m.name.strip_prefix("set ")?.to_string(),
            // A field's (`Ctx::setter_slot`).
            None => {
                let field = slot.checked_sub(i.methods.len() + i.fields.len())?;
                i.fields.get(field)?.name.clone()
            }
        };
        Some(Write {
            at: None,
            name,
            value: Some(stored(args.last()?)),
            delete: false,
        })
    }
}

/// Is `e` what `delete o.f` stores?
fn absent(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::FieldAbsent),
            ..
        }
    )
}

/// The type of the value `e` stores, out of the option or the union it is wrapped in, and out of the
/// temporary it waits in for the test of a frozen mark (`FnCx::frozen_after_value`).
fn stored(e: &Expr) -> TyId {
    match &e.kind {
        E::Block(b) => match b.value.as_deref() {
            Some(v) => {
                let init = (b.stmts.iter()).find_map(|s| match (&s.kind, &v.kind) {
                    (StmtKind::Let { local, init }, E::Local(l, _)) if local == l => init.as_ref(),
                    _ => None,
                });
                stored(init.unwrap_or(v))
            }
            None => e.ty,
        },
        E::WrapSome(inner) => stored(inner),
        E::Variant { args, .. } if args.len() == 1 => stored(&args[0]),
        _ => e.ty,
    }
}

#[cfg(test)]
mod tests {
    use super::{grow, more_than};

    #[test]
    fn what_views_assume_only_grows() {
        let names = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let mut assumed = vec![];
        // `B` is not found in the second round, and `C` only there.
        for (found, more, after) in [("B D", 2, "B D"), ("C D", 1, "B C D"), ("B C", 0, "B C D")] {
            let new = more_than(&assumed, names(found));
            assert_eq!(new.len(), more, "{found}");
            grow(&mut assumed, new);
            assert_eq!(assumed, names(after));
        }
    }
}
