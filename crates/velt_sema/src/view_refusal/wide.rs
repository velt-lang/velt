//! The fields of a view (`crate::view_refusal`) whose type holds the object's among others: a
//! `string | number`, a `string | null` or an `unknown` of a `string`, a union of object types of
//! an object one of them fits, an array of objects of another type. A read of one converts what
//! the object holds, which costs more than a copy's field, so a pair with such a field is a view
//! only where the program could tell a copy from the object ([`Ctx::cast_told`]); a write must
//! store a value of the object's own type, as to any other field that is not of the object's type.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::Fit;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::{holds_by, Seen};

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
            let core = self.view_core(want);
            if self.only_primitives(want) || matches!(self.ty.kind(core), TyKind::Array(_)) {
                return Some(vec![]);
            }
            // An object it may hold is a view too, where each object type of the program that has
            // the type's fields is one (`next: null` in the last object of a list).
            if !self.view_object(core) {
                return None;
            }
            let mut parts: Vec<(TyId, TyId)> = vec![];
            for s in self.view_sources() {
                if s != core && self.may_be(s, core) && !parts.contains(&(s, core)) {
                    parts.push((s, core));
                }
            }
            return Some(parts);
        }
        if self.dynamic(want).is_some() {
            return Some(vec![]);
        }
        let (h, w) = (self.view_core(have), self.view_core(want));
        // Each nothing the object may hold is one of the view's type.
        let holds = match (self.ty.nothing_of(have), self.ty.nothing_of(want)) {
            (None, _) => true,
            (Some(a), Some(b)) => {
                (!a.has_null() || b.has_null()) && (!a.has_undefined() || b.has_undefined())
            }
            (Some(_), None) => false,
        };
        if !holds {
            return None;
        }
        if let Some(parts) = self.element_parts(h, w) {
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

    /// Where an array of type `have` is a view at `want`, an array of objects: the types of its
    /// elements, each a view as it is read (std/lang/hooks/array_view.velt). None for one without a
    /// type of its own (`[]`, an `any[]`), whose elements are seen as what they are.
    fn element_parts(&mut self, have: TyId, want: TyId) -> Option<Vec<(TyId, TyId)>> {
        let (&TyKind::Array(h), &TyKind::Array(w)) = (self.ty.kind(have), self.ty.kind(want))
        else {
            return None;
        };
        if matches!(self.ty.kind(h), TyKind::Never) || self.dynamic(h).is_some() {
            return self.array_of_objects(want).then(Vec::new);
        }
        if let Some(parts) = self.element_parts(h, w) {
            return Some(parts);
        }
        match self.view_fit((h, false), (w, false))? {
            Fit::Checked(part) => part.map(|p| vec![p]),
            _ => None,
        }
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
    fn may_be(&self, from: TyId, to: TyId) -> bool {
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
        for t in targets {
            if !out.contains(&t) && self.view_object(t) && (open || self.has_wide_field(t)) {
                out.push(t);
            }
        }
        out
    }

    /// Notes which of [`Self::told_targets`] the program looks at as a whole.
    pub(crate) fn note_looked(&mut self, seen: &[(TyId, Span, Seen)]) {
        let mut looked = self.told_targets();
        looked.retain(|&t| self.looked_at(t, seen));
        self.object_impls.views.looked = looked;
    }

    /// Has object type `t`, or one within it, a field of a type that holds others: a union, a
    /// dynamic type, an array of objects, or an option that isn't an optional field's?
    fn has_wide_field(&mut self, t: TyId) -> bool {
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
        holds_by(self, t, &mut is, &mut FxHashSet::default())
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
    pub(crate) fn rows_in(&mut self, t: TyId, out: &mut Vec<TyId>) {
        let mut is = |cx: &mut Ctx, mut x: TyId| {
            while let TyKind::Array(e) = *cx.ty.kind(x) {
                x = cx.view_core(e);
                if cx.view_object(x) && !out.contains(&x) {
                    out.push(x);
                }
            }
            false
        };
        holds_by(self, t, &mut is, &mut FxHashSet::default());
    }

    /// Has object type `t`, or one within it, an array of object types?
    pub(crate) fn holds_rows(&mut self, t: TyId) -> bool {
        let mut is = |cx: &mut Ctx, x: TyId| cx.array_of_objects(x);
        self.view_object(t) && holds_by(self, t, &mut is, &mut FxHashSet::default())
    }

    /// Is `t` an array of object types, or of such arrays?
    fn array_of_objects(&self, t: TyId) -> bool {
        match *self.ty.kind(t) {
            TyKind::Array(e) => {
                let e = self.view_core(e);
                self.view_object(e) || self.array_of_objects(e)
            }
            _ => false,
        }
    }

    /// Could the program tell a copy at type `to` from the object of type `from` it is cast from: by
    /// a write to either, or to an object within, by a look at the whole object
    /// (`Views::looked`), or by code of the object's own?
    pub(super) fn cast_told(&mut self, from: TyId, to: TyId) -> bool {
        let views = &self.object_impls.views;
        if views.looked.contains(&to) {
            return true;
        }
        if self.runs_own_code(to) || self.runs_own_code(from) {
            return true;
        }
        let views = &self.object_impls.views;
        let writes: Vec<_> = (views.writes.iter())
            .map(|(at, name, _)| (*at, name.clone()))
            .chain(
                views
                    .element_writes
                    .iter()
                    .filter(|w| w.1.is_empty())
                    .cloned(),
            )
            .collect();
        self.holds_written(to, &writes) || self.holds_written(from, &writes)
    }
}
