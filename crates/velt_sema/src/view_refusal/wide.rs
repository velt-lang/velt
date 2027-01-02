//! The fields of a view (`crate::view_refusal`) whose type holds the object's among others: a
//! `string | number`, a `string | null` or an `unknown` of a `string`, a union of object types of
//! an object one of them fits, an array of objects of another type. A read of one converts what
//! the object holds, which costs more than a copy's field, so a pair with such a field is a view
//! only where the program could tell a copy from the object ([`Ctx::cast_told`]); a write must
//! store a value of the object's own type, as to any other field that is not of the object's type.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{Fit, Known, Uses};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::{holders::Holders, holds_by, Seen};

impl Ctx<'_> {
    /// Does a view's field of type `want` hold each value of the object's, of type `have`? The
    /// object types within that must fit in turn (none for the same type).
    pub(super) fn wide_fit(
        &mut self,
        have: TyId,
        want: TyId,
        known: &mut Known,
    ) -> Option<Vec<(TyId, TyId)>> {
        if !self.view_writes(have) {
            return None;
        }
        // A field that holds anything (one written `null` or `undefined` in the literal) is read as
        // what it holds, an array as one view.
        if self.dynamic(self.view_core(have)).is_some() {
            if let Some(parts) = known.held_parts.get(&(have, want)) {
                return parts.clone();
            }
            let parts = self.held_parts(have, want, known);
            known.held_parts.insert((have, want), parts.clone());
            return parts;
        }
        if self.dynamic(want).is_some() {
            return Some(vec![]);
        }
        let (h, w) = (self.view_core(have), self.view_core(want));
        if !self.nothings_fit(have, want) {
            return None;
        }
        if let Some(parts) = self.element_parts(h, w, known) {
            return Some(parts);
        }
        let of = self.union_members(h).unwrap_or_else(|| vec![h]);
        let to = self.union_members(w).unwrap_or_else(|| vec![w]);
        let mut parts = vec![];
        for h in of {
            if to.iter().any(|&w| {
                self.one_type(h, w)
                    || self.holds_literals_of(w, h)
                    || self.holds_literals_of(h, w)
                    || self.numbers(h, w)
            }) {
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

    /// Is `t` a `T | undefined` (an optional field's type), `T` no `null` either?
    pub(super) fn undefined_option(&self, t: TyId) -> bool {
        self.ty.nothing_of(t) == Some(crate::hir::Nothing::Undefined)
            && self.ty.nothing_of(self.view_core(t)).is_none()
    }

    /// Is an object of one of the pairs `parts`, which a field of a view of `of` has, a view, or are there none? What another noted and took
    /// to fit is forgotten.
    pub(super) fn any_views_as(
        &mut self,
        of: (TyId, TyId),
        parts: &[(TyId, TyId)],
        (uses, known, wide): (&Uses, &mut Known, bool),
        seen: &mut FxHashSet<(TyId, TyId)>,
    ) -> bool {
        let mut any = parts.is_empty();
        for &(h, w) in parts {
            let (taken, noted) = (known.taken.len(), known.tested.noted());
            if self.views_as(h, w, (uses, &mut *known, wide), seen) {
                any = true;
                continue;
            }
            known.tested.forget(noted);
            // (Each had to be a view before.)
            known.walked.rule(of);
            for pair in known.taken.drain(taken..) {
                seen.remove(&pair);
            }
        }
        any
    }

    /// The pairs of a field that holds anything, of type `have`, seen at `want`.
    fn held_parts(
        &mut self,
        have: TyId,
        want: TyId,
        known: &mut Known,
    ) -> Option<Vec<(TyId, TyId)>> {
        let core = self.view_core(want);
        if self.only_primitives(want) || matches!(self.ty.kind(core), TyKind::Array(_)) {
            return Some(vec![]);
        }
        // An object it may hold is a view too, where each object type of the program that has
        // the type's fields is one (`next: null` in the last object of a list), at each object
        // type of a union.
        let members = self.union_members(core).unwrap_or_else(|| vec![core]);
        let mut parts: Vec<(TyId, TyId)> = vec![];
        for m in members {
            if self.only_primitives(m) || matches!(self.ty.kind(m), TyKind::Array(_)) {
                continue;
            }
            // A function or an instance of a class is read as itself, or refused there: never a copy.
            if matches!(self.ty.kind(m), TyKind::FnPtr { .. }) || self.class_of(m).is_some() {
                continue;
            }
            if !self.view_object(m) {
                return None;
            }
            let sources = (known.sources).get_or_insert_with(|| self.view_sources());
            for &s in &*sources {
                // (An object with none of its fields, all optional, is none of its views.)
                if s != m
                    && self.may_be(s, m)
                    && self.shares_field(s, m)
                    && !parts.contains(&(s, m))
                {
                    parts.push((s, m));
                }
            }
        }
        parts.extend(self.open_lists(have, want, known).unwrap_or_default());
        Some(parts)
    }

    /// [`Self::wide_fit`] of an object's field of type `have` that is optional, or that may hold
    /// `undefined`, where the view's isn't: the
    /// objects of a literal's array have one type (`[{ t: "a", x: 1 }, { t: "b", y: 2 }]`), at which
    /// each lacks what the others have. A read of one that is absent stops, as its conversion does.
    pub(super) fn present_fit(&mut self, have: TyId, want: TyId, known: &mut Known) -> Option<Fit> {
        if !self.undefined_option(have) || !self.view_writes(have) {
            return None;
        }
        let core = self.view_core(have);
        match self.view_fit((core, false), (want, false)) {
            Some(Fit::Same) => Some(Fit::Present),
            Some(Fit::Checked(part)) => Some(Fit::Checked(part)),
            _ => self.wide_fit(core, want, known).map(Fit::Wide),
        }
    }

    /// Where an array of type `have` is a view at `want`, an array of objects: the types of its
    /// elements, each a view as it is read (std/lang/hooks/array_view.velt). None for one without a
    /// type of its own (`[]`, an `any[]`), whose elements are seen as what they are, also at an array
    /// of anything else. Those of a union of object types are each a view at a member.
    fn element_parts(
        &mut self,
        have: TyId,
        want: TyId,
        known: &mut Known,
    ) -> Option<Vec<(TyId, TyId)>> {
        let (&TyKind::Array(h), &TyKind::Array(w)) = (self.ty.kind(have), self.ty.kind(want))
        else {
            return None;
        };
        if matches!(self.ty.kind(h), TyKind::Never) || self.dynamic(h).is_some() {
            return Some(vec![]);
        }
        if let Some(parts) = self.element_parts(h, w, known) {
            return Some(parts);
        }
        if self.only_primitives(h) && self.holds_each(h, w) {
            return Some(vec![]);
        }
        if self.objects_only(w) && self.union_members(self.view_core(w)).is_some() {
            return self.wide_fit(h, w, known);
        }
        match self.view_fit((h, false), (w, false))? {
            Fit::Checked(part) => part.map(|p| vec![p]),
            _ => None,
        }
    }

    /// Is each value of type `have`, a primitive, one of type `want` (`string` of a `string | null`)?
    fn holds_each(&mut self, have: TyId, want: TyId) -> bool {
        let (h, w) = (self.view_core(have), self.view_core(want));
        let of = self.union_members(h).unwrap_or_else(|| vec![h]);
        let to = self.union_members(w).unwrap_or_else(|| vec![w]);
        self.nothings_fit(have, want)
            && (of.into_iter()).all(|h| {
                to.iter()
                    .any(|&w| self.one_type(h, w) || self.numbers(h, w))
            })
    }

    /// Are `a` and `b` types of numbers, of any size? A read of an `f32` or an `i32` converts the
    /// number the object holds, as a cast of that number does: a literal under `any` has `number`s.
    pub(super) fn numbers(&self, a: TyId, b: TyId) -> bool {
        let number = |t| matches!(self.ty.kind(t), TyKind::Int(_) | TyKind::Float(_));
        number(a) && number(b)
    }

    /// Is `t` a number of a size (`f32`, `i32`), or an array of them?
    fn sized_number(&self, t: TyId) -> bool {
        match *self.ty.kind(t) {
            TyKind::Array(e) => self.sized_number(self.view_core(e)),
            TyKind::Int(_) => true,
            TyKind::Float(_) => t != self.ty.f64,
            _ => false,
        }
    }

    /// Has a view's field of type `want` only some literals of what the object's, of type `have`, may
    /// hold: a `number | "auto"` of a `string`? The object is looked through as it is cast
    /// (`crate::view_refusal::walked`): another string is refused there, not where it is read.
    pub(super) fn some_literals(&mut self, have: TyId, want: TyId) -> bool {
        let (h, w) = (self.view_core(have), self.view_core(want));
        let of = self.union_members(h).unwrap_or_else(|| vec![h]);
        let to = self.union_members(w).unwrap_or_else(|| vec![w]);
        of.into_iter().any(|h| {
            !to.iter().any(|&w| self.one_type(h, w))
                && to
                    .iter()
                    .any(|&w| !self.one_type(h, w) && self.holds_literals_of(h, w))
        })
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

    /// Is each value of type `t` a string, a number, a boolean, `null` or `undefined`?
    pub(super) fn only_primitives(&mut self, t: TyId) -> bool {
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

    /// Has an object of type `from` one of the fields of object type `to`, or that has none?
    pub(super) fn shares_field(&self, from: TyId, to: TyId) -> bool {
        match self.ty.kind(to) {
            TyKind::Adt(d, _) => (self.adt(*d)).is_some_and(|a| {
                a.fields.is_empty() || a.fields.iter().any(|f| self.has_field(from, &f.name))
            }),
            _ => false,
        }
    }

    /// May an object of type `from` be one of object type `to`: has it each field that isn't
    /// optional?
    pub(crate) fn may_be(&self, from: TyId, to: TyId) -> bool {
        match self.ty.kind(to) {
            TyKind::Adt(d, _) => (self.adt(*d)).is_some_and(|a| {
                (a.fields.iter()).all(|f| f.optional || self.has_field(from, &f.name))
            }),
            _ => false,
        }
    }

    /// The object types cast to whose views are made only where the program could tell a copy
    /// (`Views::looked`): the members of a union, those given without a cast, those a
    /// record is cast to, and those with a field
    /// that may be wider than an object's, which any is where an object has a field of type `any`.
    pub(crate) fn told_targets(&mut self) -> Vec<TyId> {
        let views = &self.object_impls.views;
        let mut out = views.members.clone();
        out.extend(views.records.iter().filter(|t| !views.members.contains(t)));
        for (t, _) in &views.given {
            if !out.contains(t) {
                out.push(*t);
            }
        }
        let targets = views.targets.clone();
        let mut sources = vec![];
        if !targets.is_empty() {
            sources.clone_from(&self.object_impls.sources);
            self.own_sources(&mut sources);
        }
        let open = sources.into_iter().any(|s| self.has_open_field(s));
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
        self.object_impls.views.compared = self.compared_among(seen);
    }

    /// The object types dynamic values are converted to whose values, or one within them, the
    /// program compares by identity (`Views::compared`).
    fn compared_among(&mut self, seen: &[(TyId, Span, Seen)]) -> Vec<TyId> {
        let by = |s: &&(TyId, Span, Seen)| matches!(s.2, Seen::Identity | Seen::Key);
        let mut types: FxHashSet<TyId> = seen.iter().filter(by).map(|s| s.0).collect();
        // Beside a value that is dynamic already, any value made one anywhere may be the other.
        if types.iter().any(|&t| self.dynamic(t).is_some()) {
            let boxed = seen.iter().filter(|s| matches!(s.2, Seen::Dynamic(_)));
            types.extend(boxed.map(|s| s.0));
        }
        let mut parts = FxHashSet::default();
        for t in types {
            parts.extend(self.compared_parts(t, &mut FxHashSet::default()));
        }
        parts.retain(|&t| self.is_object_type(t));
        if parts.is_empty() {
            return vec![];
        }
        let views = &self.object_impls.views;
        let mut out = views.targets.clone();
        out.extend(views.members.iter().chain(&views.elements));
        out.extend(views.given.iter().map(|g| g.0));
        out.extend(self.instantiated_view_targets());
        out.sort_unstable();
        out.dedup();
        let mut is =
            |cx: &mut Ctx, x: TyId| parts.contains(&x) || parts.iter().any(|&p| cx.one_type(p, x));
        let mut known = Holders::default();
        out.retain(|&t| known.holds(self, t, &mut is));
        // The parts themselves: what else is seen at one (`Ctx::unkept`).
        out.extend(parts);
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Has object type `t`, or one within it, a field of a type that holds others: a union, a
    /// dynamic type, an array of objects, a number of a size, or an option that isn't an optional field's? `wide`: what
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
                    || cx.sized_number(core)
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
