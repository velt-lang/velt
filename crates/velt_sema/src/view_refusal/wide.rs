//! The fields of a view (`crate::view_refusal`) whose type holds the object's among others: a
//! `string | number`, a `string | null` or an `unknown` of a `string`, a union of object types of
//! an object one of them fits, an array of objects of another type. A read of one converts what
//! the object holds, which costs more than a copy's field, so a pair with such a field is a view
//! only where the program could tell a copy from the object ([`Ctx::cast_told`]); a write must
//! store a value of the object's own type, as to any other field that is not of the object's type.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{Fit, Known};
use crate::body::lazy_std::record_args;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::{holders::Holders, holds_by, Seen};

impl Ctx<'_> {
    /// Does a view's field of type `want` hold each value of the object's, of type `have`? The
    /// object types within that must fit in turn (none for the same type).
    pub(super) fn wide_fit(&mut self, have: TyId, want: TyId) -> Option<Vec<(TyId, TyId)>> {
        if !self.view_writes(have) {
            return None;
        }
        // A field that holds anything (one written `null` or `undefined` in the literal) is read as
        // what it holds, an array as one view.
        if self.dynamic(self.view_core(have)).is_some() {
            return self.open_parts(want);
        }
        if self.dynamic(want).is_some() {
            return Some(vec![]);
        }
        let (h, w) = (self.view_core(have), self.view_core(want));
        if !self.nothings_fit(have, want) {
            return None;
        }
        if let Some(parts) = self.element_parts(h, w) {
            return Some(parts);
        }
        if let Some(parts) = (self.entry_parts(h, w)).or_else(|| self.tuple_parts(h, w)) {
            return Some(parts);
        }
        let of = self.union_members(h).unwrap_or_else(|| vec![h]);
        let to = self.union_members(w).unwrap_or_else(|| vec![w]);
        let mut parts = vec![];
        for h in of {
            if to.iter().any(|&w| self.one_type(h, w)) {
                continue;
            }
            // An object of another type: each object type it may be seen as.
            if matches!(self.ty.kind(h), TyKind::Never) {
                continue;
            }
            if !matches!(self.ty.kind(h), TyKind::Adt(..)) {
                return None;
            }
            let before = parts.len();
            for &w in &to {
                if !self.view_object(w) {
                    continue;
                }
                if let Some(Fit::Checked(Some(part))) = self.view_fit((h, false), (w, false)) {
                    if self.may_be(h, w) {
                        parts.push(part);
                    }
                }
            }
            if parts.len() == before {
                return None;
            }
        }
        Some(parts)
    }

    /// [`Self::wide_fit`] of a field that holds anything, at `want`: each member of a union must be
    /// one it is read as
    fn open_parts(&mut self, want: TyId) -> Option<Vec<(TyId, TyId)>> {
        let core = self.view_core(want);
        if self.only_primitives(want) || self.dynamic(core).is_some() {
            return Some(vec![]);
        }
        if let Some(members) = self.union_members(core) {
            // An object read as one of several object types is a view not every operation takes yet.
            if members.iter().any(|&m| self.view_object(m)) {
                return None;
            }
            let parts = members.into_iter().map(|m| self.open_parts(m));
            return parts.collect::<Option<Vec<_>>>().map(|p| p.concat());
        }
        // An array as one view of it, an instance of a class as itself, a record of plain values as
        // a view that converts them.
        if let TyKind::Tuple(es) = self.ty.kind(core).clone() {
            let parts = es.into_iter().map(|e| self.open_parts(e));
            return parts.collect::<Option<Vec<_>>>().map(|p| p.concat());
        }
        let entry = record_args(self, core).map(|(_, v)| v);
        match entry {
            Some(v) if self.only_primitives(v) || self.dynamic(v).is_some() => return Some(vec![]),
            Some(_) => return None,
            None if matches!(self.ty.kind(core), TyKind::Array(_)) => return Some(vec![]),
            None if self.class_of(core).is_some() => return Some(vec![]),
            None => {}
        }
        // An object it may hold is a view too, where each object type of the program that has the
        // type's fields is one (`next: null` in the last object of a list).
        if !self.view_object(core) {
            return None;
        }
        let mut parts: Vec<(TyId, TyId)> = vec![];
        for s in self.view_sources() {
            if s != core && self.may_be(s, core) && !parts.contains(&(s, core)) {
                parts.push((s, core));
            }
        }
        Some(parts)
    }

    /// [`Self::wide_fit`] of an object's optional field of type `have` where the view's isn't: the
    /// objects of a literal's array have one type (`[{ t: "a", x: 1 }, { t: "b", y: 2 }]`), at which
    /// each lacks what the others have. A read of one that is absent stops, as its conversion does.
    pub(super) fn present_fit(&mut self, have: TyId, want: TyId) -> Option<Fit> {
        if !self.undefined_option(have) || !self.view_writes(have) {
            return None;
        }
        let core = self.view_core(have);
        match self.view_fit((core, false), (want, false)) {
            Some(Fit::Same) => Some(Fit::Present),
            Some(Fit::Checked(part)) => Some(Fit::Checked(part)),
            _ => self.wide_fit(core, want).map(Fit::Wide),
        }
    }

    /// Where an array of type `have` is a view at `want`, an array of objects: the types of its
    /// elements, each a view as it is read (std/lang/hooks/array_view.velt). None for one without a
    /// type of its own (`[]`, an `any[]`), whose elements are seen as what they are, also at an array
    /// of anything else. Those of a union of object types are each a view at a member.
    fn element_parts(&mut self, have: TyId, want: TyId) -> Option<Vec<(TyId, TyId)>> {
        let (&TyKind::Array(h), &TyKind::Array(w)) = (self.ty.kind(have), self.ty.kind(want))
        else {
            return None;
        };
        if matches!(self.ty.kind(h), TyKind::Never) || self.dynamic(h).is_some() {
            return Some(vec![]);
        }
        if let Some(parts) = self.element_parts(h, w) {
            return Some(parts);
        }
        if self.objects_only(w) && self.union_members(self.view_core(w)).is_some() {
            return self.wide_fit(h, w);
        }
        // Strings as elements that may be `null` too: each is read as it is.
        if self.only_primitives(h) && self.only_primitives(w) {
            return self.wide_fit(h, w);
        }
        match self.view_fit((h, false), (w, false))? {
            Fit::Checked(part) => part.map(|p| vec![p]),
            _ => None,
        }
    }

    /// Where an object of type `have`, or a record, is a view at `want`, a record with string keys
    /// (velt_vir `record_view.rs`): the types of its members, each a view as it is read.
    fn entry_parts(&mut self, have: TyId, want: TyId) -> Option<Vec<(TyId, TyId)>> {
        let (k, v) = record_args(self, want)?;
        if k != self.ty.str_ {
            return None;
        }
        let members: Vec<TyId> = match record_args(self, have) {
            Some((k, h)) if k == self.ty.str_ => vec![h],
            Some(_) => return None,
            None => (self.view_fields(have)?.into_iter()).map(|f| f.1).collect(),
        };
        let mut parts = vec![];
        for h in members {
            if self.dynamic(v).is_none() && !self.one_type(h, v) {
                parts.extend(match self.view_fit((h, false), (v, false)) {
                    Some(Fit::Same | Fit::Read) => vec![],
                    Some(Fit::Checked(part)) => part.into_iter().collect(),
                    _ => self.wide_fit(h, v)?,
                });
            }
        }
        Some(parts)
    }

    /// Where an array or a tuple of type `have` is a view at `want`, a tuple (velt_vir
    /// `tuple_view.rs`): the types of its elements, each a view as it is read.
    fn tuple_parts(&mut self, have: TyId, want: TyId) -> Option<Vec<(TyId, TyId)>> {
        let TyKind::Tuple(to) = self.ty.kind(want).clone() else {
            return None;
        };
        let of = match self.ty.kind(have).clone() {
            TyKind::Array(h) => vec![h; to.len()],
            TyKind::Tuple(hs) if hs.len() == to.len() => hs,
            _ => return None,
        };
        let mut parts = vec![];
        for (h, w) in of.into_iter().zip(to) {
            // The elements of a literal's array are of any of its types, each of one that fits.
            let members = self.union_members(h).unwrap_or_else(|| vec![h]);
            let mut fits = false;
            for m in members {
                let read =
                    |cx: &mut Self, t: TyId| cx.only_primitives(t) || cx.dynamic(t).is_some();
                if self.one_type(m, w) || read(self, m) && read(self, w) {
                    fits = true;
                } else if let Some(Fit::Checked(part)) = self.view_fit((m, false), (w, false)) {
                    fits = true;
                    parts.extend(part);
                }
            }
            if !fits {
                return None;
            }
        }
        Some(parts)
    }

    /// Is each nothing (`null`, `undefined`) a value of type `have` may be one of type `want`?
    pub(super) fn nothings_fit(&self, have: TyId, want: TyId) -> bool {
        match (self.ty.nothing_of(have), self.ty.nothing_of(want)) {
            (None, _) => true,
            (Some(a), Some(b)) => {
                (!a.has_null() || b.has_null()) && (!a.has_undefined() || b.has_undefined())
            }
            (Some(_), None) => false,
        }
    }

    /// Is `t` (or its payload) an enum, or a union with one, whose values an `any` holds as a
    /// number or a string?
    pub(crate) fn enum_in(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        match self.union_members(core) {
            Some(members) => members.into_iter().any(|m| self.enum_in(m)),
            None => match *self.ty.kind(core) {
                TyKind::Adt(d, _) => self.enum_info(d).is_some(),
                _ => false,
            },
        }
    }

    /// The names of the fields of object type `t` an object may be without.
    pub(super) fn optional_fields(&mut self, t: TyId) -> Vec<String> {
        (self.view_fields(t).into_iter().flatten())
            .filter(|f| f.2)
            .map(|f| f.0)
            .collect()
    }

    /// Is each value of type `t` a string, a number, a boolean, `null` or `undefined`?
    fn only_primitives(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        match self.union_members(core) {
            Some(members) => members.into_iter().all(|m| self.only_primitives(m)),
            None => matches!(
                self.ty.kind(core),
                TyKind::Str
                    | TyKind::Bool
                    | TyKind::Int(_)
                    | TyKind::Float(_)
                    | TyKind::Literal(_)
                    | TyKind::Never
            ),
        }
    }

    /// May an object of type `from` be one of object type `to`: has it each field that isn't
    /// optional?
    pub(super) fn may_be(&self, from: TyId, to: TyId) -> bool {
        match self.ty.kind(to) {
            TyKind::Adt(d, _) => (self.adt(*d)).is_some_and(|a| {
                (a.fields.iter()).all(|f| f.optional || self.has_field(from, &f.name))
            }),
            _ => false,
        }
    }

    /// The object types cast to whose views are made only where the program could tell a copy
    /// (`Views::looked`): the members of a union, those given without a cast, and those with a field
    /// that may be wider than an object's, which any is where an object has a field of type `any`.
    pub(crate) fn told_targets(&mut self) -> Vec<TyId> {
        let views = &self.object_impls.views;
        let mut out = views.members.clone();
        for (t, _) in &views.given {
            if !out.contains(t) {
                out.push(*t);
            }
        }
        let targets = views.targets.clone();
        let sources = self.object_impls.sources.clone();
        let open = !targets.is_empty() && sources.into_iter().any(|s| self.has_open_field(s));
        let mut wide = Holders::default();
        for t in targets {
            if !out.contains(&t)
                && self.view_object(t)
                && (open || self.has_wide_field(t, &mut wide))
            {
                out.push(t);
            }
        }
        out
    }

    /// Notes which of [`Self::told_targets`] the program looks at as a whole.
    pub(crate) fn note_looked(&mut self, seen: &[(TyId, Span, Seen)]) {
        let targets = self.told_targets();
        self.object_impls.views.looked = self.looked_at(targets, seen);
    }

    /// Has object type `t`, or one within it, a field of a type that holds others: a union, a
    /// dynamic type, an array of objects, or an option that isn't an optional field's? `wide`: what
    /// is known of others.
    fn has_wide_field(&mut self, t: TyId, wide: &mut Holders) -> bool {
        let mut is = |cx: &mut Ctx, x: TyId| {
            let TyKind::Adt(d, _) = *cx.ty.kind(x) else {
                return false;
            };
            if !cx.is_object_type(x) {
                return false;
            }
            let fields: Vec<(TyId, bool)> = (cx.adt(d).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| (f.ty, f.optional)))
                .collect();
            fields.into_iter().any(|(f, optional)| {
                let core = cx.view_core(f);
                cx.dynamic(core).is_some()
                    || cx.union_members(core).is_some()
                    || cx.array_of_objects(core)
                    || core != f && !optional
            })
        };
        wide.holds(self, t, &mut is)
    }

    /// Has object type `t` a field that holds anything (`{ id: any }`)?
    fn has_open_field(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = *self.ty.kind(t) else {
            return false;
        };
        self.is_object_type(t)
            && (self.adt(d).into_iter()).any(|a| {
                a.fields
                    .iter()
                    .any(|f| self.dynamic(self.view_core(f.ty)).is_some())
            })
    }

    /// The object types in the arrays that object type `t`, or one within it, has in its fields.
    /// `seen`: the types looked at before.
    pub(crate) fn rows_in(&mut self, t: TyId, seen: &mut FxHashSet<TyId>, out: &mut Vec<TyId>) {
        let mut is = |cx: &mut Ctx, mut x: TyId| {
            while let TyKind::Array(e) = *cx.ty.kind(x) {
                x = cx.view_core(e);
                for m in cx.union_members(x).unwrap_or_else(|| vec![x]) {
                    if cx.view_object(m) && !out.contains(&m) {
                        out.push(m);
                    }
                }
            }
            false
        };
        holds_by(self, t, &mut is, seen);
    }

    /// Has object type `t`, or one within it, an array of object types? `rows`: what is known of
    /// others.
    pub(crate) fn holds_rows(&mut self, t: TyId, rows: &mut Holders) -> bool {
        let mut is = |cx: &mut Ctx, x: TyId| cx.array_of_objects(x);
        self.view_object(t) && rows.holds(self, t, &mut is)
    }

    /// Is `t` an array of object types, or of such arrays?
    fn array_of_objects(&mut self, t: TyId) -> bool {
        match *self.ty.kind(t) {
            TyKind::Array(e) => self.objects_only(e) || self.array_of_objects(self.view_core(e)),
            _ => false,
        }
    }

    /// Is `t` (or its payload) an object type, or a union of object types alone?
    fn objects_only(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        match self.union_members(core) {
            Some(members) => members.into_iter().all(|m| self.view_object(m)),
            None => self.view_object(core),
        }
    }

    /// Could the program tell a copy at type `to` from the object of type `from` it is cast from: by
    /// a write to either, or to an object within, by a look at the whole object
    /// (`Views::looked`), or by code of the object's own?
    pub(super) fn cast_told(&mut self, from: TyId, to: TyId, known: &mut Known) -> bool {
        let views = &self.object_impls.views;
        if views.looked.contains(&to) {
            return true;
        }
        let mut is = |cx: &mut Ctx, x: TyId| {
            let views = &cx.object_impls.views;
            let (writes, elements) = (views.writes.len(), views.element_writes.len());
            cx.has_own_code(x)
                || (0..writes).any(|i| {
                    let (at, name, _) = &cx.object_impls.views.writes[i];
                    let (at, name) = (*at, name.clone());
                    cx.written_at(x, at, &name)
                })
                // An element of an array replaced.
                || (0..elements).any(|i| {
                    let (at, name) = &cx.object_impls.views.element_writes[i];
                    let (at, whole) = (*at, name.is_empty());
                    whole && cx.written_at(x, at, "")
                })
        };
        known.told.holds(self, to, &mut is) || known.told.holds(self, from, &mut is)
    }
}
