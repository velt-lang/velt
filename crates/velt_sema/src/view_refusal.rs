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
use crate::timings;

mod added;
pub(crate) mod assumed;
pub(crate) mod early;
pub(crate) mod early_fills;
mod elsewhere;
mod fits;
mod frozen;
mod index;
pub(crate) mod kept;
mod known;
mod lists;
mod names;
mod only_read;
mod open_records;
mod same_type;
mod says;
mod strings;
mod tested;
mod uses;
mod walked;
mod wide;
mod writes;

pub(crate) use assumed::ViewsFound;
use assumed::{assumed_now, grow, more_than};
use index::Index;
use kept::Noted;
use known::Known;
pub(crate) use same_type::LookKept;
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
        let (accepted, all, extended) =
            timings::pass("views: asked at the end", || self.accepted_views());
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
        let tests = more_than(&assumed.view_tests, self.object_impls.views.tests.clone());
        grow(&mut assumed.view_tests, tests);
        let tests = self.tested_writes();
        let mut tests = more_than(&assumed.view_tests, tests);
        if !self.object_impls.views.tests.is_empty() {
            // (std's part of such a write is there.)
            grow(&mut assumed.view_tests, tests.clone());
            self.take_tests(std::mem::take(&mut tests));
        }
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
                let r = assumed::told(&widened);
                format!("views: first {first}, first to add a field {extends}, classes that gain one {c}, tested writes {t}, fields given room {r}")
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
    pub(crate) fn fills_stopped(&mut self, assumed: &mut crate::body::lazy_std::Assumed) -> bool {
        let stopped = self.object_impls.views.stopped;
        if let Some(made) = self.fills_made_late(assumed) {
            return made;
        }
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
        self.with_types_kept(|cx| cx.accepted_in_look())
    }

    fn accepted_in_look(&mut self) -> Accepted {
        self.start_views();
        if let Some(kept) = self.kept_views() {
            return kept;
        }
        let mut noted = Noted::default();
        // For the tests, in no release: a look at every pair says the same.
        #[cfg(debug_assertions)]
        if crate::check_work::views_compared() {
            let before = self.object_impls.views.clone();
            let every = self.find_accepted(true, &mut noted);
            let after = std::mem::replace(&mut self.object_impls.views, before);
            let found = self.find_accepted(false, &mut noted);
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
        self.find_accepted(false, &mut noted)
    }

    /// Before the look: what of a former one is gone, and what is only read is out of it.
    fn start_views(&mut self) {
        self.object_impls.views.stopped = false;
        timings::pass("views: only read", || self.leave_read_only());
    }

    /// The pairs of the casts the program writes: of records, and in generic code.
    fn written_casts(&mut self) -> Vec<(TyId, TyId)> {
        let mut cast = timings::pass("views: record casts", || self.record_casts());
        cast.extend(timings::pass("views: generic casts", || {
            self.generic_cast_views()
        }));
        cast
    }

    /// [`Self::accepted_views`]; `every`: with a look at each pair, not those of the [`Index`] alone.
    /// `noted`: for a reload.
    fn find_accepted(&mut self, every: bool, noted: &mut Noted) -> Accepted {
        let mut casts = self.object_impls.views.targets.clone();
        let sites = timings::pass("views: list sites", || self.list_sites(&casts));
        let deferred = timings::pass("views: instantiated", || self.instantiated_view_targets());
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
            true => timings::pass("views: sources", || self.view_sources()),
            false => vec![],
        };
        sources.retain(|&s| self.view_record(s).is_some() || !self.declared_by_std(s));
        // Those that lack a required field, of an object no such cast is of: no view.
        let mut unmade: FxHashSet<(TyId, TyId)> = FxHashSet::default();
        let mut uses = Uses::default();
        if !sources.is_empty() || casting {
            uses = timings::pass("views: uses", || self.view_uses());
        }
        let mut known = Known::of(&uses);
        sources.extend(self.std_sources(&casts, (&uses, &mut known)));
        let index = timings::pass("views: index", || Index::of(self, &sources, &mut known));
        let all = || (0..sources.len()).collect::<Vec<_>>();
        let began = std::time::Instant::now();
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
                    if self.copied_as_before(s, t, &uses) {
                        continue;
                    }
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
            let mut more = self.member_pairs(&sources, &mut may);
            more.extend(self.element_pairs(&sources, &mut may));
            more.retain(|&(s, t)| !self.copied_as_before(s, t, &uses));
            pairs.extend(more);
        }
        crate::timings::record("views: pairs of the casts", began.elapsed());
        pairs.extend(self.list_pairs(&casts, &sites));
        // The casts the program writes, whatever the object lacks.
        let cast = self.written_casts();
        noted.casts(&cast);
        cast.iter().for_each(|p| _ = unmade.remove(p));
        pairs.extend(cast.iter().copied());
        let written: FxHashSet<(TyId, TyId)> = cast.into_iter().collect();
        let cast_to: FxHashSet<TyId> = match casting {
            true => casts.iter().copied().collect(),
            false => FxHashSet::default(),
        };
        let converted: FxHashSet<TyId> = sources.iter().copied().collect();
        pairs.retain(|&p| !self.std_refused(p, (&uses, &mut known)));
        let functions = self.function_pairs(&casts);
        if pairs.is_empty() && !given {
            noted.unseen(&known.tested.casts, || uses.by_name(), vec![]);
            return (functions, true, vec![]);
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
        let mut given = timings::pass("views: pairs of the given", || {
            self.given_pairs(&sources, &mut may, &mut held, noted.placed())
        });
        given.retain(|&(s, t)| !self.copied_as_before(s, t, &uses));
        pairs.extend(given);
        let began = std::time::Instant::now();
        let mut known = known.into_inner();
        known.walked.asked = self.newly_asked(&pairs);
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
            known.walked.start();
            let array = self.is_list(s);
            let record = self.view_record(s).is_some();
            let from = record
                || array
                || self.view_object(s)
                || self.literal_struct(s)
                || self.object_class(s) && !self.std_refused((s, t), (&uses, &mut known));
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
                known.walked.start();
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
                let new = known.walked.end((s, t), &seen);
                let first = pairs.len();
                let mut seen: Vec<_> = seen.into_iter().collect();
                seen.sort_unstable();
                self.within_records((s, t), &seen, &mut known, &mut pairs);
                for m in self.held_as_any(&seen, &mut known) {
                    let may = match every {
                        true => (0..sources.len()).collect(),
                        false => index.fitting(self, m, (&uses, &mut known)),
                    };
                    let may = may.into_iter().map(|i| sources[i]);
                    let mut more = self.got_elsewhere(may, m, (&uses, &mut known));
                    more.retain(|&(s, t)| !self.copied_as_before(s, t, &uses));
                    got.extend(more.iter().map(|p| (self.view_core(p.0), p.1)));
                    pairs.extend(more);
                }
                if new {
                    let more = pairs[first..].iter();
                    let more = more.map(|p| (self.view_core(p.0), self.view_core(p.1)));
                    known.walked.asked.extend(more);
                }
                out.extend(seen.into_iter().filter(|p| found.insert(*p)));
            } else {
                all &= !getter;
                if self.stops_otherwise(s, t) {
                    self.object_impls.views.stopped |= self.cast_told(s, t, &mut known);
                }
            }
        }
        crate::timings::record("views: pairs judged", began.elapsed());
        out.extend(functions);
        let extended = timings::pass("views: extended", || {
            self.extended_by(&out, &uses, &mut known)
        });
        let copies = self.keep_unseen_copies(&known.tested);
        noted.unseen(&known.tested.casts, || uses.by_name(), copies);
        self.object_impls.views.unkept =
            timings::pass("views: unkept", || self.unkept(&found, &mut known));
        self.object_impls.views.unfit = known.tested.unfit_names(self);
        self.object_impls.views.tested = known.tested.all();
        self.object_impls.views.walked = known.walked.all();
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
        // (Not of what else std declares, such as an `any` or an array: as fits.rs tells.)
        let refused = self.object_class(from) && self.std_refused((from, to), (uses, &mut *known));
        let fits = !refused && self.fields_view_as((from, to), (uses, &mut *known, wide), seen);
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
        let undeletable = array || self.object_class(from) || self.literal_struct(from);
        for (name, have, fit) in &fits {
            // One a view added is kept beside the object's own (`crate::extra_keys`).
            let own = undeletable && !matches!(fit, Fit::Missing { .. });
            if own && uses.writes_of(name).any(|w| w.delete) {
                if !known.tested.stops_delete(to) {
                    return false;
                }
                known.walked.rule((from, to));
            }
            self.note_unsure((uses, &mut *known), (from, to), (name, *have, fit));
            let part = match fit {
                // A dynamic field that always is there is not deleted.
                Fit::Same if self.dynamic(self.view_core(*have)).is_some() => {
                    let kept = !held.iter().any(|f| f.0 == *name && f.2);
                    let mut deletes = uses.writes_of(name).filter(|w| w.delete && w.name == *name);
                    if deletes.next().is_some() {
                        if kept && !known.tested.stops_delete(to) {
                            return false;
                        }
                        known.walked.rule((from, to));
                    }
                    continue;
                }
                Fit::Method if !known.tested.method(uses, (from, to), name) => return false,
                Fit::Method if known.walked.tests => {
                    known.walked.rule((from, to));
                    continue;
                }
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
                // Where a copy could be told, the object itself answers: what can't be deleted stops.
                if w.delete && record.is_none() && (absent || known.tested.stops_delete(to)) {
                    if !absent {
                        known.walked.rule((from, to));
                    }
                    continue;
                }
                let value = self.written_as(w, to, name, &mut *known);
                let takes = match (record, value) {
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
                // Of a type that was a copy before, no write is refused that the copy took: it is a view
                // only where the object, a literal that is given room for the value, can hold it.
                if tested && !self.given_room(from) && self.some_literals_of(to, name, (*have, fit))
                {
                    return false;
                }
                if tested && known.tested.takes(w, (from, to), name) {
                    known.tested.unfit(from, name);
                    if known.walked.tests {
                        known.walked.rule((from, to));
                    }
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
            let blocked = !takes_all && uses.dynamic.iter().any(|n| hit(n));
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
                && blocked
                && *dynamic.get_or_insert_with(|| known.dynamic.has(self, to))
            {
                known.walked.rule((from, to));
                if !takes_all && through_any {
                    // The object tests what it is given there, and a literal's property may hold it.
                    if !known.tested.on {
                        return false;
                    }
                    known.tested.unfit(from, name);
                }
            }
            // What a field that holds anything has is an object of one of the types: each that is a
            // view by itself is one there.
            if matches!(fit, Fit::Wide(_)) && self.dynamic(self.view_core(*have)).is_some() {
                if !self.any_views_as((from, to), part, (uses, &mut *known, wide), seen) {
                    return false;
                }
                continue;
            }
            parts.extend(part);
        }
        (parts.into_iter()).all(|(h, w)| self.views_as(h, w, (uses, known, wide), seen))
    }

    /// `t` without its option.
    pub(crate) fn view_core(&self, t: TyId) -> TyId {
        self.present(t)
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
        if self.object_class(t) {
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
