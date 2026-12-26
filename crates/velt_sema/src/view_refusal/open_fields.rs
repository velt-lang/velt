//! The fields of object literals held as an `any` that get a value of another type than the one
//! they are written with, through a type the object is seen at (#6861): `const s: any = { v: "a" }`
//! beside `const w: { v: string | null } = s` and `w.v = null`. With the type of its value the
//! field can't hold what is written, and the object can't be a view at that type
//! ([`Ctx::views_as`]): the write would go to a copy. Such a field is an `any` from the start, as
//! an array whose elements are written through `any` is (body/expr/written_literals.rs), but only
//! where the program could see that the object lacks the write (view_refusal/lost_writes.rs): reads
//! and writes through a view cost several times those of a copy. Which ones is known once the
//! bodies are checked: the program is checked again with them (`crate::rounds`), and no other
//! program pays for it.

use velt_common::Span;
use velt_syntax::ast;

use super::Known;
use crate::body::switch::cases::strip_parens;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The fields of literals held as an `any` (module docs).
#[derive(Clone, Default)]
pub(crate) struct OpenFields {
    /// Those the program has: the literal's type, the field's name and where it is
    /// written.
    literals: Vec<(TyId, String, Span)>,
    /// Those that are an `any`, by where the name is written.
    assumed: Vec<Span>,
    /// Those this round found must be.
    found: Vec<Span>,
}

crate::units::codec::structs! {
    OpenFields { literals, assumed, found }
}

impl FnCx<'_, '_> {
    /// Is the property whose name is at `name`, of a literal held as an `any`, one that is an
    /// `any` (module docs)?
    pub(crate) fn opened_field(&self, name: Span) -> bool {
        self.cx.object_impls.views.open.assumed.contains(&name)
    }

    /// Notes the fields of the object literal of `props`, of type `t`, held as an `any`, and those
    /// of the literals in it.
    pub(crate) fn note_open_literal(&mut self, t: TyId, props: &[ast::ObjectProp]) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        for p in props {
            let (name, value) = match p {
                ast::ObjectProp::KeyValue(k, v) => (k, Some(v)),
                ast::ObjectProp::Shorthand(k) => (k, None),
                _ => continue,
            };
            let Some(field) = self.cx.field_type(t, &name.name) else {
                continue;
            };
            let literals = &mut self.cx.object_impls.views.open.literals;
            literals.push((t, name.name.clone(), name.span));
            if let Some(v) = value {
                self.note_open_value(field, v);
            }
        }
    }

    /// [`Self::note_open_literal`] of each object literal among the elements `elems` of an array
    /// literal of type `t`, where an `exp` is expected.
    pub(crate) fn note_open_elems(&mut self, exp: Option<TyId>, t: TyId, elems: &[ast::Expr]) {
        let dynamic = self.hint(exp).is_some_and(|t| self.cx.dynamic(t).is_some());
        if let (true, &TyKind::Array(e)) = (dynamic, self.cx.ty.kind(t)) {
            elems.iter().for_each(|x| self.note_open_value(e, x));
        }
    }

    fn note_open_value(&mut self, t: TyId, e: &ast::Expr) {
        let e = strip_parens(e);
        match &e.kind {
            ast::ExprKind::Array(xs) => {
                if let TyKind::Array(e) = *self.cx.ty.kind(t) {
                    xs.iter().for_each(|x| self.note_open_value(e, x));
                }
            }
            ast::ExprKind::Object(props) => {
                // Literals of different fields in one array: each member may be its type.
                for m in self.cx.union_members(t).unwrap_or_else(|| vec![t]) {
                    self.note_open_literal(m, props);
                }
            }
            _ => {}
        }
    }
}

impl Ctx<'_> {
    /// The type of the field `name` of object type `t`.
    fn field_type(&mut self, t: TyId, name: &str) -> Option<TyId> {
        let fields = self.view_fields(t)?;
        fields.into_iter().find(|f| f.0 == name).map(|f| f.1)
    }

    /// Can the field `name` of the literals of type `from` be an `any`, for a view at `to`? The
    /// object types within that must fit then.
    pub(super) fn openable(
        &mut self,
        from: TyId,
        to: TyId,
        name: &str,
        known: &mut Known,
    ) -> Option<Vec<(TyId, TyId)>> {
        let views = &self.object_impls.views;
        // One that may be deleted is optional instead (`crate::deleted_props`): a field that holds
        // anything can't be deleted yet.
        if views.absent.iter().any(|n| n == name) || views.deleted.iter().any(|d| d.1 == name) {
            return None;
        }
        let literals = &views.open.literals;
        if !literals.iter().any(|l| l.1 == name && l.0 == from) {
            return None;
        }
        let want = self.field_type(to, name)?;
        let any = self.any_type()?;
        self.open_fit(any, want, known)
    }

    /// The fields `fields` of literals must be an `any` (`crate::view_refusal`).
    pub(super) fn open_fields(&mut self, fields: Vec<(TyId, String)>) {
        let open = &mut self.object_impls.views.open;
        for (t, name) in fields {
            for l in open.literals.iter().filter(|l| l.0 == t && l.1 == name) {
                if !open.assumed.contains(&l.2) && !open.found.contains(&l.2) {
                    open.found.push(l.2);
                }
            }
        }
    }

    /// Did this round find some that aren't an `any` yet?
    pub(super) fn fields_to_open(&self) -> bool {
        !self.object_impls.views.open.found.is_empty()
    }

    /// Did this round find more of them? Then the program is checked again with them.
    pub(crate) fn open_fields_grown(&mut self, assumed: &mut Vec<Span>) -> bool {
        let found = std::mem::take(&mut self.object_impls.views.open.found);
        assumed.extend(&found);
        !found.is_empty()
    }

    pub(crate) fn assume_open_fields(&mut self, assumed: &[Span]) {
        self.object_impls.views.open.assumed = assumed.to_vec();
    }

    /// `wide_fit` of a field that holds anything: it is read as what it holds, an array as one
    /// view. An object it may hold is a view too, where each object type of the program that has
    /// the type's fields is one (`next: null` in the last object of a list).
    pub(super) fn open_fit(
        &mut self,
        have: TyId,
        want: TyId,
        known: &mut Known,
    ) -> Option<Vec<(TyId, TyId)>> {
        let core = self.view_core(want);
        let members = self.union_members(core).unwrap_or_else(|| vec![core]);
        let mut parts: Vec<(TyId, TyId)> = vec![];
        for m in members {
            // (An `any` or an `unknown` is read as the value itself.)
            let whole = self.only_primitives(m) || self.dynamic(m).is_some();
            if whole || matches!(self.ty.kind(m), TyKind::Array(_)) {
                continue;
            }
            // An enum's value is a number or a string there. One object at its type too: a class
            // instance, a function, a promise, a tuple.
            if self.enum_in(m)
                || self.class_of(m).is_some()
                || matches!(
                    self.ty.kind(m),
                    TyKind::FnPtr { .. } | TyKind::Promise(..) | TyKind::Tuple(_)
                )
            {
                continue;
            }
            if !self.view_object(m) {
                return None;
            }
            let sources = (known.sources).get_or_insert_with(|| self.view_sources());
            for &s in &*sources {
                if s != m && self.may_be(s, m) && !parts.contains(&(s, m)) {
                    parts.push((s, m));
                }
            }
        }
        parts.extend(self.open_lists(have, want, known).unwrap_or_default());
        Some(parts)
    }
}
