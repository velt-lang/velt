//! Views of records ([`super`]): one held as `any` and cast to an object type is that record, where
//! a copy would lose what is written to either. The objects of a value `JSON.parse` gives as an
//! `any` or `unknown` are such records (std/encoding/json/read_any.velt), so `JSON.parse(text) as Cfg`
//! of an `unknown` is a view of what was parsed, and so is each object within it.
//!
//! A field is read and written through `any`, by its key: a key the record lacks is an absent
//! optional field, and a `TypeError` where a field that must be there is read. A record of `any`
//! values may hold anything, so each of the type's fields must be of a type a value held as `any`
//! is read as in place, not copied: a primitive, an `any`, a function, a class's instance, an array,
//! a record, a tuple, an object type that fits in turn or a union of these. A record of one type of values has fields of that type.

use rustc_hash::FxHashSet;

use super::Known;
use crate::any_iface_sites::held_types;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::holds_by;

impl Ctx<'_> {
    /// The types of the records the program holds as `any`, by themselves or within another value.
    pub(crate) fn record_sources(&mut self) -> Vec<TyId> {
        let views = &self.object_impls.views;
        let none = views.targets.is_empty() && views.members.is_empty();
        if none && views.elements.is_empty() && views.given.is_empty() && !views.generic {
            return vec![];
        }
        let mut out = self.held_records();
        out.extend(self.parsed_record().filter(|r| !out.contains(r)));
        out
    }

    /// Does the program itself hold a record as `any`?
    fn holds_records(&mut self) -> bool {
        !self.held_records().is_empty()
    }

    /// The types of the records the program converts to `any`, by themselves or within a value.
    fn held_records(&mut self) -> Vec<TyId> {
        let (mut out, mut seen) = (vec![], FxHashSet::default());
        let mut note = |cx: &mut Ctx, t: TyId| {
            let string = |k: TyId| matches!(cx.ty.kind(k), TyKind::Str);
            if cx.record_type_args(t).is_some_and(|(k, _)| string(k)) && !cx.has_type_params(t) {
                out.push(t);
            }
            false
        };
        for t in held_types(self) {
            holds_by(self, t, &mut note, &mut seen);
        }
        out
    }

    /// The type of the objects `JSON.parse` makes of a text read as `any`, where the program does.
    fn parsed_record(&mut self) -> Option<TyId> {
        if !self.object_impls.views.parsed {
            return None;
        }
        let d = self.prelude_adt("Record")?;
        let (string, any) = (self.ty.str_, self.any_type()?);
        Some(self.ty.intern(TyKind::Adt(d, vec![string, any])))
    }

    /// The pairs of `records` and the types that may view them (module docs), added to `out`: those
    /// of `casts`, and those dynamic values are converted to in another way where the program could
    /// tell a copy, as for objects ([`Self::member_pairs`], [`Self::element_pairs`],
    /// [`Self::given_pairs`]).
    pub(super) fn record_pairs(
        &mut self,
        records: &[TyId],
        casts: &[TyId],
        known: &mut Known,
        out: &mut Vec<(TyId, TyId)>,
    ) {
        let mut pairs: Vec<(TyId, TyId)> = (records.iter())
            .flat_map(|&r| casts.iter().map(move |&t| (r, t)))
            .collect();
        pairs.extend(self.member_pairs(records));
        pairs.extend(self.element_pairs(records));
        pairs.extend(self.given_pairs(records, &mut |cx, t| known.dynamic.has(cx, t)));
        // What `JSON.parse` gives, in a program that holds no other record as an `any`: each read
        // through a view asks the record for the key, so one that only reads its values keeps the
        // copies, where they can be made at all.
        let copied = !self.object_impls.views.expected
            && self.any.as_ref().is_some_and(|a| a.members)
            && matches!(records, [r] if Some(*r) == self.parsed_record() && !self.holds_records());
        for (r, t) in pairs {
            let mut seen = vec![];
            if !out.contains(&(r, t))
                && !(copied && !self.record_told(t, known))
                && !self.may_hold_frozen(t, known)
                && !self.may_hold_frozen(r, known)
                && self.record_views_as((r, records), t, &mut seen)
            {
                seen.retain(|p| !out.contains(p));
                out.extend(seen);
            }
        }
    }

    /// Could the program tell a copy at type `t` from the record it is made of: by a write to either,
    /// or a look at the whole object ([`Self::cast_told`])?
    fn record_told(&mut self, t: TyId, known: &mut Known) -> bool {
        let views = &self.object_impls.views;
        views.looked.contains(&t)
            || (views.writes.iter())
                .any(|(at, ..)| at.is_some_and(|w| self.record_type_args(w).is_some()))
            || self.told_within(t, known)
    }

    /// May the record `r` be a view at object type `t`? `seen`: the pairs met on the way, which it
    /// is one with (a recursive type is taken to fit where it is met again).
    fn record_views_as(
        &mut self,
        (r, records): (TyId, &[TyId]),
        t: TyId,
        seen: &mut Vec<(TyId, TyId)>,
    ) -> bool {
        if seen.contains(&(r, t)) {
            return true;
        }
        seen.push((r, t));
        let (Some((_, v)), Some(fields)) = (self.record_type_args(r), self.view_fields(t)) else {
            return false;
        };
        // `Object.assign` from a view lists its type's fields, a record's keys are its own.
        if !self.view_object(t) || self.assigned_at(t) {
            return false;
        }
        let any = self.dynamic(v).is_some();
        (fields.into_iter()).all(|(_, want, optional)| match any {
            true => self.open_field((r, records), want, seen),
            false => {
                let core = self.view_core(want);
                self.one_type(v, want) || optional && self.one_type(v, core)
            }
        })
    }

    /// Is a field of type `want` one a value held as `any` in a record is read as in place?
    fn open_field(
        &mut self,
        (r, records): (TyId, &[TyId]),
        want: TyId,
        seen: &mut Vec<(TyId, TyId)>,
    ) -> bool {
        let core = self.view_core(want);
        if self.only_primitives(want) || self.dynamic(core).is_some() {
            return true;
        }
        // The one function or instance held, checked as it is read.
        if matches!(self.ty.kind(core), TyKind::FnPtr { .. }) || self.class_of(core).is_some() {
            return true;
        }
        // Each a view of the one held, that converts what it holds as it is read.
        if let TyKind::Array(e) = *self.ty.kind(core) {
            return self.open_field((r, records), e, seen);
        }
        if let Some((_, v)) = self.record_type_args(core) {
            return self.open_field((r, records), v, seen);
        }
        if let TyKind::Tuple(es) = self.ty.kind(core).clone() {
            return (es.into_iter()).all(|e| self.open_field((r, records), e, seen));
        }
        if let Some(members) = self.union_members(core) {
            return (members.into_iter()).all(|m| self.open_field((r, records), m, seen));
        }
        if !self.view_object(core) || self.list_view_type(core).is_some() {
            return false;
        }
        // Any record the program holds as `any` may be in it.
        let of =
            |cx: &Ctx, r: TyId| (cx.record_type_args(r)).is_some_and(|a| cx.dynamic(a.1).is_some());
        (records.iter()).all(|&s| !of(self, s) || self.record_views_as((s, records), core, seen))
    }
}
