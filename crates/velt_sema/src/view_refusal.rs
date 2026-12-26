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
//! - an optional field the object lacks. A write to it is Node's new property: an object whose
//!   type can keep keys it doesn't declare (`crate::extra_keys::keeps`) gets it (#5791,
//!   [`Views::extended`](crate::object_view_demand::Views)); no write names one of another object,
//!   a class instance say. An object that has none of the type's fields is a view only where the
//!   program writes one of them;
//! - of a type that holds the object's among others, where a copy could be told from the object
//!   (view_refusal/wide.rs).
//!
//! A field of the object's type that a view can't write (`Ctx::view_writes`: one of an interface,
//! say) is one no write names either. A write to a getter without a setter is a `TypeError`: none
//! may name one either, nor a
//! class's `readonly` field. A view of a class instance or of a literal with accessors goes
//! through `any`, which doesn't delete such an object's properties yet, and whose accessor calls
//! end the process on an error: no delete may name a field of one, and no accessor of one in the
//! view's type may throw. A view converts itself to a string as the object it views does
//! (velt_sema `object_text.rs` `view_text`).
//!
//! Any other field of another type would be converted at each read, so a write into it would
//! go to a value nothing else holds.
//!
//! **An array** (or a tuple) is viewed at a type whose fields it has, which is `length` alone (`xs
//! as { length: number }`): beside it only optional fields, which no write names ([`lists`]). So
//! is one in a field of the object viewed.
//!
//! The fields of a view of a record are its entries (`crate::record_cast_views`).
//!
//! **The writes.** A write to a field of the same type works as in a program without views. A
//! write to one of the others must store a value of the object's own field's type
//! ([`Ctx::takes_write`]): `c.x = v`, or an interface's or a bound's setter. One of another type
//! makes the field of a literal held as an `any` hold anything (view_refusal/open_fields.rs), and is
//! a `TypeError` where the program could see that the object never got it
//! (view_refusal/lost_writes.rs); elsewhere the pair is no view. A write through a
//! key known only at run time (`c[k] = v` in a generic body), or through `any` where a value of
//! the view's type may have become one, has no such value.
//!
//! **Copied keys.** A spread of a view (`{ ...v }`, a rest pattern) copies the object's own keys,
//! those the view's type lacks into the hidden field of the new object (`crate::extra_keys`).
//! `Object.assign` from one copies the type's fields only: no pair whose object has fields the type
//! lacks is one where the program does that ([`Ctx::assigned_at`]). The writes that fill a spread's
//! new object (its optional fields, set once present) are no writes to a view: nothing else holds
//! that object yet. The readers of a whole object (`Object.keys`, `in`,
//! `for...in`, `JSON.stringify`, `structuredClone`, `console.log`) read a view's object itself.
//!
//! **Frozen objects.** A view's write goes to the object through `any`, which tests the mark of a
//! frozen object of an object type (`crate::freezable`). It doesn't see that an array, a class's
//! instance or an object of a generic type is frozen, so no pair holding one the program freezes is
//! a view ([`Ctx::may_hold_frozen`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, Expr, LitValue, LocalDef, TyId, TyKind};
use crate::object_copies::holders::{Held, Holders};
use crate::visit_ref as visit;

mod added;
mod frozen;
mod lists;
pub(crate) mod lost_writes;
mod only_read;
pub(crate) mod open_fields;
mod same_type;
mod strings;
mod which_object;
mod wide;
mod writes;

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
    /// Where it is, if known.
    span: Span,
}

/// What the program's own code does that a view could tell from a copy.
#[derive(Default)]
struct Uses {
    writes: Vec<Write>,
    /// The names of the fields written through `any` (empty: any name).
    dynamic: Vec<String>,
    /// The types converted to `any`.
    to_any: Vec<TyId>,
}

/// What the pass found out about types, each looked at once however many pairs it is in.
struct Known {
    /// The types whose values may hold a frozen one ([`Ctx::may_hold_frozen`]).
    frozen: Holders,
    /// What a value that became an `any` (`Uses::to_any`) may be or hold.
    dynamic: Held,
    /// The types whose objects a program could tell from a copy ([`Ctx::cast_told`]).
    told: Holders,
    /// [`Ctx::view_sources`], once a field that holds anything asked for them: the list may take a
    /// walk over the whole program.
    sources: Option<Vec<TyId>>,
    /// The arrays and tuples the program holds as `any` ([`Ctx::held_lists`]), once such a field
    /// asked for them.
    lists: Option<Vec<TyId>>,
    /// The fields that would have to hold anything for the pair looked at to fit
    /// (view_refusal/open_fields.rs).
    opens: Vec<(TyId, String)>,
    /// The program's reads, once asked for (view_refusal/lost_writes.rs).
    reads: Option<lost_writes::Reads>,
    /// A value the object's field may not hold is written through the pair looked at, and the
    /// fields written through an `any` that may be such a view.
    misfit: bool,
    dynamic_writes: Vec<(TyId, String)>,
    /// The pair looked at is one an interface's getter reads.
    getter: bool,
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
    /// An optional field the object lacks, which a write adds to it.
    Missing,
    /// One type, which a view can't write yet ([`Ctx::view_writes`]): no write may name it.
    Read,
    /// A type that holds the object's among others (`string | number` or `unknown` for a
    /// `string`), whose writes are checked, with the object types within that must fit
    /// (view_refusal/wide.rs).
    Wide(Vec<(TyId, TyId)>),
}

impl Ctx<'_> {
    /// Once every body is checked: must the program be checked again, expecting views (a pair was
    /// accepted that the bodies weren't checked for), or with none (no pair was, or one an
    /// interface's getter reads was not)? Not asked of a round whose analysis stopped before the
    /// object copies' check ([`Ctx::copies_checked`]): the program's writes, which decide the
    /// views of generic casts (`Ctx::generic_cast_views`), aren't known there, and the round that
    /// follows it (its throws sets grew) decides. A check by units stopped so in the round that
    /// first expected views and refused them for good.
    pub(crate) fn views_changed(&mut self, assumed: &mut crate::body::lazy_std::Assumed) -> bool {
        let views = &self.object_impls.views;
        if !self.copies_checked || views.refused || !views.expected && !views.asked() {
            return false;
        }
        let (accepted, all, extended) = self.accepted_views();
        // The next round decides, with the literals' fields that hold anything then.
        if self.fields_to_open() {
            return false;
        }
        // The hooks that keep an added key are demanded in a round that knows of one.
        let late = !extended.is_empty() && !self.object_impls.views.extends;
        self.object_impls.views.accepted = accepted;
        self.object_impls.views.extended = extended;
        let any = !self.object_impls.views.accepted.is_empty();
        if self.object_impls.views.expected && !(any && all) {
            assumed.no_views = true;
            return true;
        }
        if any && all && (late || !self.object_impls.views.expected) {
            assumed.views = true;
            assumed.view_extends |= late;
            return true;
        }
        if !all {
            // The bodies weren't checked for the others either.
            self.object_impls.views.accepted.clear();
            self.object_impls.views.extended.clear();
        }
        false
    }

    /// Does the conversion of an object of type `s` given at type `t` without a cast stop where it
    /// would make a copy ([`Views::fills`]), as the program could tell the copy from the object? Not
    /// where something else gives the member slots, with which it makes the copy
    /// ([`Self::fills_stopped`]).
    ///
    /// [`Views::fills`]: crate::object_view_demand::Views::fills
    fn conversion_stops(&mut self, s: TyId, t: TyId, known: &mut Known) -> bool {
        !self.members_asked
            && self.object_impls.views.fills.contains(&t)
            && self.may_be(s, t)
            && self.cast_told(s, t, known)
    }

    /// Once the views are known ([`Self::views_changed`]): must the program be checked again without
    /// the member slots only [`Views::fills`] gave it? Not where anything else gives them
    /// ([`Ctx::members_asked`]): the next round would be this one again. What std's code asks for
    /// doesn't count, as the slots themselves make more of it live.
    /// Skipping it assumes nothing (`no_fills` stays off), so every later round asks again: one that
    /// something else starts, in which nothing else gives the slots any more, is followed by the
    /// round without them.
    ///
    /// [`Views::fills`]: crate::object_view_demand::Views::fills
    pub(crate) fn fills_stopped(&self, assumed: &mut crate::body::lazy_std::Assumed) -> bool {
        let stopped = self.object_impls.views.stopped && !assumed.no_fills && !self.members_asked;
        assumed.no_fills |= stopped;
        stopped
    }

    /// The pairs (object type, view type) a cast may make a view of: those of the types cast to
    /// and the object types converted to `any`, those the getters read, and those of their
    /// object fields. Whether every pair a getter reads is one. And the object types that get a
    /// field through one ([`Ctx::extended_by`]).
    fn accepted_views(&mut self) -> (Vec<(TyId, TyId)>, bool, Vec<TyId>) {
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
                    // A view that adds a field is one of an object such a cast is of.
                    if self.cast_makes(s, from, &mut made) || !self.lacks_optional_of(s, t) {
                        pairs.push((s, t));
                    }
                }
            }
            pairs.extend(self.member_pairs(&sources));
            pairs.extend(self.element_pairs(&sources));
        }
        pairs.extend(self.list_pairs(&casts, &sites));
        pairs.extend(self.record_casts());
        pairs.extend(self.generic_cast_views());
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
            opens: vec![],
            reads: None,
            misfit: false,
            dynamic_writes: vec![],
            getter: false,
        };
        sources.retain(|&s| !self.declared_by_std(s));
        // Those given without a cast, from here on.
        let given_from = pairs.len();
        pairs.extend(self.given_pairs(&sources, &mut |cx, t| known.dynamic.has(cx, t)));
        let mut functions = Holders::default();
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
                && !self.may_hold_frozen(s, &mut known)
                && !self.may_hold_frozen(t, &mut known);
            known.opens.clear();
            known.getter = getter;
            known.misfit = false;
            known.dynamic_writes.clear();
            let mut fits = may && self.views_as(s, t, (&uses, &mut known, false), &mut seen);
            // With fields of wider types where a copy could be told from the object.
            if may && !fits && !getter && !record && self.cast_told(s, t, &mut known) {
                seen.clear();
                known.opens.clear();
                known.misfit = false;
                known.dynamic_writes.clear();
                fits = self.views_as(s, t, (&uses, &mut known, true), &mut seen);
            }
            // An object with an array in a field, whose copy says the same.
            fits &= !(copied.contains(&t) && !array && seen.iter().any(|p| self.is_list(p.0)));
            // A copy, which costs less, does where the object can't hold what is written and the
            // program sees no write to either (view_refusal/lost_writes.rs).
            // So it does at a type with functions given without a cast, as an options object's.
            let copy_first =
                known.misfit || i >= given_from && self.runs_own_code(t, &mut functions);
            fits &= !copy_first || getter || self.sees_write(t, &seen, &uses, &mut known);
            // Where the conversion of a value given without a cast stops today it goes on doing so
            // (`Views::stopped`): the `catch` around it takes that, and not a later write's error.
            fits &= !known.misfit
                || getter
                || !known.opens.is_empty()
                || !self.conversion_stops(s, t, &mut known);
            if fits && !getter && !known.opens.is_empty() {
                self.open_fields(std::mem::take(&mut known.opens));
            } else if fits && known.opens.is_empty() {
                let mut seen: Vec<_> = seen.into_iter().collect();
                seen.sort_unstable();
                out.extend(seen.into_iter().filter(|p| found.insert(*p)));
            } else {
                all &= !getter;
                self.object_impls.views.stopped |= self.conversion_stops(s, t, &mut known);
            }
        }
        let extended = self.extended_by(&out, &uses, &mut known);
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
        let held = self.view_fields(from).unwrap_or_default();
        if fits.iter().all(|f| matches!(f.2, Fit::Missing))
            && !self.writes_one(to, &names, uses, false)
        {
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
            let own = undeletable && !matches!(fit, Fit::Missing);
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
                Fit::Same | Fit::Missing => continue,
                Fit::Read | Fit::Present => &[][..],
                Fit::Checked(part) | Fit::Unwritten(part) => part.as_slice(),
                Fit::Wide(parts) => parts,
            };
            let hit = |n: &str| n.is_empty() || n == name;
            // An optional field can be deleted, unlike one that is always there and may hold
            // `undefined`; of one the object lacks (`None`) a `delete` does nothing.
            let optional = held.iter().find(|f| f.0 == *name).map(|f| f.2);
            // Is a value written that the object's field may not hold?
            let mut misfit = false;
            for w in uses.writes.iter().filter(|w| hit(&w.name)) {
                let here = match w.at {
                    None => true,
                    Some(t) if t == to => true,
                    Some(t) => (self.view_fields(t)).is_some_and(|fs| {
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
                if here && (never || !takes) {
                    // What a record holds is told by its own check, and its entries aren't opened.
                    if never || w.delete || w.name.is_empty() || record.is_some() {
                        return false;
                    }
                    misfit = true;
                    // One at another type is of that type's own pair.
                    known.misfit |= w.at.is_none_or(|t| t == to);
                }
            }
            // A field that holds anything takes what is written through `any`.
            let takes_all = matches!(fit, Fit::Present)
                || matches!(fit, Fit::Wide(_)) && self.dynamic(self.view_core(*have)).is_some();
            // A record takes it by its own check.
            if record.is_none()
                && !takes_all
                && uses.dynamic.iter().any(|n| hit(n))
                && *dynamic.get_or_insert_with(|| known.dynamic.has(self, to))
            {
                if matches!(fit, Fit::Unwritten(_) | Fit::Read)
                    || uses.dynamic.contains(&String::new())
                {
                    return false;
                }
                (misfit, known.misfit) = (true, true);
                known.dynamic_writes.push((from, name.clone()));
            }
            if misfit {
                if let Some(open) = self.openable(from, to, name, known) {
                    known.opens.push((from, name.clone()));
                    parts.extend(open);
                    continue;
                }
                // The view's write is a `TypeError`.
                if known.getter {
                    return false;
                }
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
        let (have, want) = (self.view_fields(from)?, self.view_fields(to)?);
        let (mut out, mut shared) = (vec![], false);
        for (name, w, optional) in want {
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
                None if optional => (w, self.missing_fit(from, w)),
                None => return None,
            };
            shared |= matches!(fit, Fit::Missing);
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

    /// Can a view write a field of type `t` (velt_vir's `any_unboxable`)? Not one of an
    /// interface, or a union with one.
    fn view_writes(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        if let Some(members) = self.union_members(core) {
            return members.into_iter().all(|m| self.view_writes(m));
        }
        if self.dynamic(core).is_some() {
            return true;
        }
        match *self.ty.kind(core) {
            TyKind::Adt(d, _) => self.adt(d).is_some() || self.enum_info(d).is_some(),
            TyKind::Bool
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Str
            | TyKind::Symbol
            | TyKind::Array(_)
            | TyKind::Tuple(_)
            | TyKind::FnPtr { .. }
            | TyKind::Promise(..)
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Unit => true,
            _ => false,
        }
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

    /// Is a value of type `value` one an object's field of type `have` holds as it is?
    fn takes_write(&mut self, have: TyId, value: TyId) -> bool {
        if self.one_type(have, value) || self.dynamic(have).is_some() {
            return true;
        }
        let (h, v) = (self.view_core(have), self.view_core(value));
        // An optional field takes what its type without `undefined` does.
        if h != have && v == value && self.undefined_option(have) && self.one_type(h, value) {
            return true;
        }
        let nothing = v == value || self.ty.nothing_of(have) == self.ty.nothing_of(value);
        nothing && self.holds_literals_of(h, v)
    }

    /// Is `t` a literal type, or a union of them, whose values all are of the primitive type
    /// `of`?
    pub(crate) fn holds_literals_of(&mut self, of: TyId, t: TyId) -> bool {
        match self.union_members(t) {
            Some(members) => members.into_iter().all(|m| self.holds_literals_of(of, m)),
            None => matches!(
                (self.ty.kind(of), self.ty.kind(t)),
                (TyKind::Str, TyKind::Literal(LitValue::Str(_)))
                    | (TyKind::Bool, TyKind::Literal(LitValue::Bool(_)))
                    | (
                        TyKind::Float(_) | TyKind::Int(_),
                        TyKind::Literal(LitValue::Int(..) | LitValue::Float(..))
                    )
            ),
        }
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
            Some(Ok(w)) => out.writes.push(w),
            Some(Err(w)) => {
                fresh.insert((w.at, w.name));
            }
            None => {}
        };
        for (i, d) in self.defs.iter().enumerate() {
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            match d {
                Some(Def::Fn(f)) => visit::exprs(&f.body.block, &mut |e| scan(e, &f.body.locals)),
                Some(Def::Global(g)) => visit::exprs_in(&g.init, &mut |e| scan(e, &[])),
                _ => {}
            }
        }
        for (i, info) in self.info.iter().enumerate() {
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            match info {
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
                    span: Span::DUMMY,
                });
            }
        }
        out
    }
}
