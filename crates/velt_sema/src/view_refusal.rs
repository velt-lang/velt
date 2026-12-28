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
//!   writes that one (#5159), there or where the object gets it before the cast ([`elsewhere`]);
//! - of a type that holds the object's among others (a `string` for an `"a" | "b"` too), where a
//!   copy could be told from the object (view_refusal/wide.rs).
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
//! The fields of a view of a record are its entries (`crate::record_cast_views`), those of a record
//! of `any` objects, arrays and functions too ([`open_records`]).
//! **The writes.** A write to a field of the same type works as in a program without views. A
//! write to one of the others must store a value of the object's own field's type
//! ([`Ctx::takes_write`]): `c.x = v`, or an interface's or a bound's setter. A write through a
//! key known only at run time (`c[k] = v` in a generic body), or through `any` where a value of
//! the view's type may have become one, has no such value, but a tag takes any, and a view may be
//! made all the same, where the write is tested as it is made ([`tested`]).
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

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

mod added;
mod assumed;
pub(crate) mod early;
pub(crate) mod early_fills;
mod elsewhere;
mod frozen;
mod index;
mod known;
mod lists;
mod only_read;
mod open_records;
mod same_type;
mod strings;
mod tested;
mod uses;
mod wide;
mod writes;

pub(crate) use assumed::ViewsFound;
use assumed::{assumed_now, grow, more_than};
use index::Index;
use known::Known;
use uses::{Uses, Write};

/// What [`Ctx::accepted_views`] finds.
type Accepted = (Vec<(TyId, TyId)>, bool, Vec<TyId>);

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
    /// A method of the class, which a write would replace: the write is refused.
    Method,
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
        let views_on = views.expected;
        let (accepted, all, extended) = self.accepted_views();
        // The hooks that keep an added key are demanded in a round that knows of one.
        let extends = !extended.is_empty() && !self.object_impls.views.extends;
        // `extends` may be on for a write that names its object, before a class is found.
        let classes = crate::extra_keys::added_classes(self, &extended);
        let mut classes = more_than(&assumed.added_classes, classes);
        // A literal's property is given room for what is written to it (`crate::deleted_props`).
        let unfit = std::mem::take(&mut self.object_impls.views.unfit);
        let mut widened = more_than(&assumed.widened, unfit);
        self.keep_literal_names(&mut widened);
        let roomier = !widened.is_empty();
        let tests = match roomier {
            true => vec![],
            false => more_than(&assumed.view_tests, self.tested_writes()),
        };
        if views_on && all && !accepted.is_empty() && !extends && tests.is_empty() && !roomier {
            classes = early::take_unasked(self, assumed, classes);
        }
        let late = extends || !classes.is_empty();
        self.object_impls.views.accepted = accepted;
        self.object_impls.views.extended = extended;
        let any = !self.object_impls.views.accepted.is_empty();
        if self.object_impls.views.expected && !(any && all) {
            return assumed_now(&mut assumed.no_views);
        }
        let first = !self.object_impls.views.expected;
        if any && all && (late || !tests.is_empty() || roomier || first) {
            crate::timings::say(|| {
                let (c, t) = (assumed::told(&classes), assumed::told(&tests));
                format!("views: first {first}, first to add a field {extends}, classes that gain one {c}, tested writes {t}")
            });
            let mut more = !classes.is_empty() || !tests.is_empty() || roomier;
            grow(&mut assumed.widened, widened);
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
    fn accepted_views(&mut self) -> Accepted {
        // For the tests, in no release: a look at every pair says the same.
        #[cfg(debug_assertions)]
        if crate::check_work::views_compared() {
            let before = self.object_impls.views.clone();
            let every = self.find_accepted(true);
            let after = std::mem::replace(&mut self.object_impls.views, before);
            let found = self.find_accepted(false);
            // Their order says nothing: a pair two casts make may be found at the later one.
            let told = |found: &Accepted, v: &crate::object_view_demand::Views| {
                let (mut pairs, all, mut extended) = found.clone();
                pairs.sort_unstable();
                extended.sort_unstable();
                let mut unkept = v.unkept.clone();
                unkept.sort_unstable();
                format!(
                    "{pairs:?} {all} {extended:?} {unkept:?} {:?} {:?} {:?}",
                    v.stopped, v.tested, v.casts
                )
            };
            let (all, index) = (told(&every, &after), told(&found, &self.object_impls.views));
            assert!(
                all == index,
                "ICE: the index of views leaves out a pair: {all} {index}"
            );
            return found;
        }
        self.find_accepted(false)
    }

    /// [`Self::accepted_views`]; `every`: with a look at each pair, not those of the [`Index`] alone.
    fn find_accepted(&mut self, every: bool) -> Accepted {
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
        let casting = !(casts.is_empty() && views.members.is_empty() && views.elements.is_empty());
        let mut sources = match given || casting {
            true => self.view_sources(),
            false => vec![],
        };
        sources.retain(|&s| self.view_record(s).is_some() || !self.declared_by_std(s));
        // Those that lack a required field, of an object no such cast is of: no view.
        let mut unmade: FxHashSet<(TyId, TyId)> = FxHashSet::default();
        let mut uses = Uses::default();
        if !sources.is_empty() {
            uses = self.view_uses();
        }
        let mut known = Known::of(&uses);
        let index = Index::of(self, &sources, &mut known);
        let all = || (0..sources.len()).collect::<Vec<_>>();
        // What the program's casts to each type are of.
        let mut casts_of: FxHashMap<TyId, Vec<Option<TyId>>> = FxHashMap::default();
        let mut made = FxHashMap::default();
        if casting {
            for (f, t) in self.object_impls.views.casts_from.clone() {
                casts_of.entry(t).or_default().push(f);
            }
            for t in deferred {
                casts_of.entry(t).or_default().push(None);
            }
            known.note_casts(self, &casts, &casts_of);
            for &t in &casts {
                let from = casts_of.get(&t).map_or(&[][..], Vec::as_slice);
                let may = match every {
                    true => all(),
                    false => index.cast(self, (t, from), &mut made, (&uses, &mut known)),
                };
                crate::check_work::add_view_pairs(may.len());
                for s in may.into_iter().map(|i| sources[i]) {
                    match self.adding_pair((s, t), from, &mut made, (&uses, &mut known)) {
                        Some(false) => continue,
                        Some(true) => _ = unmade.insert((s, t)),
                        None => {}
                    }
                    pairs.push((s, t));
                }
            }
            let mut may = |cx: &mut Self, t: TyId| match every {
                true => all(),
                false => index.fitting(cx, t, (&uses, &mut known)),
            };
            pairs.extend(self.member_pairs(&sources, &mut may));
            pairs.extend(self.element_pairs(&sources, &mut may));
        }
        pairs.extend(self.list_pairs(&casts, &sites));
        // The casts the program writes, whatever the object lacks.
        let mut cast = self.record_casts();
        cast.extend(self.generic_cast_views());
        cast.iter().for_each(|p| _ = unmade.remove(p));
        pairs.extend(cast.iter().copied());
        let written: FxHashSet<(TyId, TyId)> = cast.into_iter().collect();
        let cast_to: FxHashSet<TyId> = match casting {
            true => casts.iter().copied().collect(),
            false => FxHashSet::default(),
        };
        let converted: FxHashSet<TyId> = sources.iter().copied().collect();
        pairs.retain(|&(s, _)| self.view_record(s).is_some() || !self.declared_by_std(s));
        if pairs.is_empty() && !given {
            return (vec![], true, vec![]);
        }
        if sources.is_empty() {
            uses = self.view_uses();
            known = Known::of(&uses);
        }
        let known = RefCell::new(known);
        let mut may = |cx: &mut Self, t: TyId| match every {
            true => all(),
            false => index.fitting(cx, t, (&uses, &mut known.borrow_mut())),
        };
        let mut held = |cx: &mut Self, t: TyId| known.borrow_mut().dynamic.has(cx, t);
        pairs.extend(self.given_pairs(&sources, &mut may, &mut held));
        let mut known = known.into_inner();
        crate::check_work::add_view_pairs(pairs.len());
        let mut found: FxHashSet<(TyId, TyId)> = FxHashSet::default();
        // Those of `Ctx::got_elsewhere`, which no cast makes: what the casts to the type are of says nothing.
        let mut got: FxHashSet<(TyId, TyId)> = FxHashSet::default();
        let mut out: Vec<(TyId, TyId)> = vec![];
        let mut all = true;
        let mut next = 0;
        while let Some(&(s, t)) = pairs.get(next) {
            let i = next;
            next += 1;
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
            // The index names no pair that a cast can't make: asked of those that come here another way.
            let mut unmade = |cx: &mut Self, known: &mut Known| match every {
                true => unmade.contains(&(s, t)),
                false => {
                    let asked = cast_to.contains(&t)
                        && converted.contains(&s)
                        && !written.contains(&(s, t));
                    let of = casts_of.get(&t).map_or(&[][..], Vec::as_slice);
                    asked && cx.adding_pair((s, t), of, &mut made, (&uses, known)) == Some(true)
                }
            };
            let may = from
                && self.view_object(t)
                && (got.contains(&(s, t)) || !unmade(self, &mut known))
                && !self.may_hold_frozen(s, &mut known)
                && !self.may_hold_frozen(t, &mut known);
            // (Told already, where it is of a record of `any`, which holds objects of any type.)
            let open = record
                && self
                    .view_record(s)
                    .is_some_and(|v| self.dynamic(v).is_some());
            let mut fits = may && self.views_as(s, t, (&uses, &mut known, open), &mut seen);
            // With fields of wider types where a copy could be told from the object.
            if may && !fits && !getter && !record && self.cast_told(s, t, &mut known) {
                seen.clear();
                known.tested.on = self.stops_otherwise(s, t);
                if !known.tested.on {
                    known.tested.on = self.cast_seen((s, t), &uses, &mut known);
                }
                fits = self.views_as(s, t, (&uses, &mut known, true), &mut seen);
            }
            known.tested.end(fits);
            // An object with an array in a field, whose copy says the same.
            fits &= !(copied.contains(&t) && !array && seen.iter().any(|p| self.is_list(p.0)));
            if fits {
                let mut seen: Vec<_> = seen.into_iter().collect();
                seen.sort_unstable();
                self.within_records((s, t), &seen, &mut known, &mut pairs);
                for m in self.held_as_any(&seen, &mut known) {
                    let may = match every {
                        true => (0..sources.len()).collect(),
                        false => index.fitting(self, m, (&uses, &mut known)),
                    };
                    let may = may.into_iter().map(|i| sources[i]);
                    let more = self.got_elsewhere(may, m, (&uses, &mut known));
                    got.extend(more.iter().map(|p| (self.view_core(p.0), p.1)));
                    pairs.extend(more);
                }
                out.extend(seen.into_iter().filter(|p| found.insert(*p)));
            } else {
                all &= !getter;
                if self.stops_otherwise(s, t) {
                    self.object_impls.views.stopped |= self.cast_told(s, t, &mut known);
                }
            }
        }
        let extended = self.extended_by(&out, &uses, &mut known);
        self.keep_unseen_copies(&known.tested);
        self.object_impls.views.unkept = self.unkept(&found, &mut known);
        self.object_impls.views.unfit = known.tested.unfit_names(self);
        self.object_impls.views.tested = known.tested.all();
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
        known.taken.push((from, to));
        // One met again is taken to fit, so what doesn't fit then never does.
        let asked = (from, to, wide, known.tested.on);
        if known.unfit.contains(&asked) {
            return false;
        }
        let fits = self.fields_view_as((from, to), (uses, &mut *known, wide), seen);
        if !fits {
            known.unfit.insert(asked);
        }
        fits
    }

    /// [`Self::views_as`] of a pair not asked of before.
    fn fields_view_as(
        &mut self,
        (from, to): (TyId, TyId),
        (uses, known, wide): (&Uses, &mut Known, bool),
        seen: &mut FxHashSet<(TyId, TyId)>,
    ) -> bool {
        crate::check_work::add_view_pairs(1);
        let Some(fits) = self.view_fits(from, to, (&mut *known, wide)) else {
            return false;
        };
        let names: Vec<&str> = fits.iter().map(|f| f.0.as_str()).collect();
        let held = known.fields_of(self, from).unwrap_or_default();
        if !self.adds_written(&fits, (from, to), (uses, &mut *known)) {
            return false;
        }
        // `Object.assign` lists the type's fields, where Node lists the object's own keys, a
        // record's too; and neither it nor a spread lists an array's indices.
        let record = self.view_record(from);
        let array = self.is_list(from);
        let listed = array || record.is_some();
        let more = held.iter().any(|f| !names.contains(&f.0.as_str()));
        if (listed || more) && self.assigned_at(to) || array && self.spread_at(to) {
            return false;
        }
        let (mut parts, mut dynamic) = (vec![], None);
        // Nothing deletes a property of a class instance or of a literal with accessors
        // through `any` yet.
        let undeletable = array || self.view_class(from) || self.literal_struct(from);
        for (name, have, fit) in &fits {
            // One a view added is kept beside the object's own (`crate::extra_keys`).
            let own = undeletable && !matches!(fit, Fit::Missing { .. });
            if own && uses.writes_of(name).any(|w| w.delete) {
                return false;
            }
            let part = match fit {
                // A dynamic field that always is there is not deleted.
                Fit::Same if self.dynamic(self.view_core(*have)).is_some() => {
                    let kept = !held.iter().any(|f| f.0 == *name && f.2);
                    if kept && (uses.writes_of(name)).any(|w| w.delete && w.name == *name) {
                        return false;
                    }
                    continue;
                }
                Fit::Method if !known.tested.method(uses, (from, to), name) => return false,
                Fit::Same | Fit::Missing { .. } | Fit::Method => continue,
                Fit::Read | Fit::Present => &[][..],
                Fit::Checked(part) | Fit::Unwritten(part) => part.as_slice(),
                Fit::Wide(parts) => parts,
            };
            let hit = |n: &str| n.is_empty() || n == name;
            // An optional field can be deleted, unlike one that is always there and may hold
            // `undefined`; of one the object lacks (`None`) a `delete` does nothing.
            let optional = held.iter().find(|f| f.0 == *name).map(|f| f.2);
            let tag = record.is_none() && self.literal_of(to, name, (*have, fit));
            for w in uses.writes_of(name) {
                let here = match w.at {
                    None => true,
                    Some(t) if t == to => true,
                    Some(t) => (known.fields_of(self, t)).is_some_and(|fs| {
                        fs.iter().all(|f| names.contains(&f.0.as_str()))
                            && (record.is_none() || self.seen_as(to, &fs, name))
                    }),
                };
                // The object may have the field always, which can't be deleted then.
                let kept = record.is_none() && optional != Some(true);
                let never = matches!(fit, Fit::Unwritten(_) | Fit::Read)
                    || w.delete && kept && matches!(fit, Fit::Wide(_));
                let absent = optional.is_none() || optional == Some(true) && !never;
                if w.delete && record.is_none() && absent {
                    continue;
                }
                let takes = match (record, w.value) {
                    // Of a type unknown here (`x[k] = v` in a generic body): one of the view's
                    // fields', each of which the record holds as it is.
                    (Some(_), None) => true,
                    // A record of `any` holds an object or an array itself.
                    (Some(of), Some(v)) => {
                        self.dynamic(of).is_some() || self.record_holds(of, v, w.delete)
                    }
                    (None, v) => v.is_some_and(|v| self.takes_write(*have, v)),
                };
                let fits = !never && takes;
                // (A record's writes stop on their own: `record_cast_views`.)
                let tested =
                    here && record.is_none() && !never && !fits && !self.takes_symbol(*have);
                // A value of the wider type, for the object's field of literals: one it can't
                // hold is refused as it is written.
                if tested
                    && !w.delete
                    && w.at.is_some()
                    && self.literals_seen_wider(to, name, (*have, fit))
                {
                    known.tested.note((from, to), name);
                    continue;
                }
                if tested && known.tested.takes(w, (from, to), name) {
                    known.tested.unfit(from, name);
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
            // (An element's index, `xs[i] = v`, is no key.)
            let keys = self.object_impls.views.unknown_keys;
            let through_any = (uses.dynamic.iter()).any(|n| hit(n) && (keys || !n.is_empty()));
            // Nor is one a view's own where only the view's field may be absent: an `any` of the view
            // is the object itself, which tests what is written into its field of the one type. (Not
            // where one deletes it, and the object always has it.)
            let deleted =
                (self.object_impls.views.deleted.iter()).any(|(at, n)| at.is_none() && hit(n));
            let takes_all = takes_all
                || matches!(fit, Fit::Checked(None))
                    && !tag
                    && !(deleted && optional != Some(true))
                    && {
                        let want = known.fields_of(self, to).unwrap_or_default();
                        let want = want.iter().find(|f| f.0 == *name).map(|f| f.1);
                        want.is_some_and(|w| {
                            self.one_type(self.view_core(*have), self.view_core(w))
                        })
                    };
            // A record takes it by its own check.
            if tag && uses.names(name) || self.computed_tag(from, to, (name, *have)) {
                known.tested.tag((from, to), name);
            }
            if !tag
                && record.is_none()
                && !takes_all
                && through_any
                && *dynamic.get_or_insert_with(|| known.dynamic.has(self, to))
            {
                // The object tests what it is given there, and a literal's property may hold it.
                if !known.tested.on || deleted && optional != Some(true) {
                    return false;
                }
                known.tested.unfit(from, name);
            }
            // What a field that holds anything has is an object of one of the types: each that is a
            // view by itself is one there.
            if matches!(fit, Fit::Wide(_)) && self.dynamic(self.view_core(*have)).is_some() {
                let mut any = part.is_empty();
                for &(h, w) in part {
                    let (taken, noted) = (known.taken.len(), known.tested.noted());
                    if self.views_as(h, w, (uses, &mut *known, wide), seen) {
                        any = true;
                        continue;
                    }
                    known.tested.forget(noted);
                    for pair in known.taken.drain(taken..) {
                        seen.remove(&pair);
                    }
                }
                if !any {
                    return false;
                }
                continue;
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
            return match self.dynamic(v).is_some() {
                true => self.open_record_fits(v, to, known),
                false => self.record_fits(v, to),
            };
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
                        // A field that always is there and may hold `undefined`
                        // (`constructor(public p?: T)`) is as one that may be absent. What holds
                        // anything is tested at each read, `undefined` too.
                        None if wide
                            && (optional
                                || !o && !self.undefined_option(h)
                                || self.dynamic(self.view_core(h)).is_some()) =>
                        {
                            Fit::Wide(self.wide_fit(h, w, known)?)
                        }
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
                None if known.tested.on && self.replaces_method(from, &name, w) => {
                    shared = true;
                    (w, Fit::Method)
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
}
