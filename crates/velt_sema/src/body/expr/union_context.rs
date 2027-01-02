//! The types an object literal's functions take their parameters from where a union of object
//! types is expected and no single member is the literal's (`union_member_for` picks none:
//! `{ onError: (e) => … }` for `{ onError?: (e: Error) => void; k?: number } | { id: number }`).
//! The literal is then an object of its own type, converted to the union as a whole. As in
//! TypeScript, a property's value is checked against what the members of the union that have
//! the property declare, leaving out the members the literal's own literals rule out
//! (`kind: "b"`). Several function types count where they take the same parameters; one with
//! fewer parameters than the function written is left out.
//!
//! And the member that a literal with accessors made itself ([`FnCx::own_member`]).

use velt_common::Span;
use velt_syntax::ast;

use super::assign_paths::strip_parens;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// The member of the union expected where `exp` is that is the own interface of the literal at
    /// `span`. A function's body may be checked again once its result is inferred
    /// (`crate::body::recursion`): the literal it returns then meets the interface it was given the
    /// first time, beside members that its names may fit as well.
    pub(super) fn own_member(&mut self, exp: Option<TyId>, span: Span) -> Option<TyId> {
        let u = self.hint(exp)?;
        self.cx.union_def(u)?;
        let members = self.cx.union_members(u)?;
        members.into_iter().find(|t| match self.cx.ty.kind(*t) {
            TyKind::Dyn(d, _) => {
                self.cx.literal_ifaces.contains(d)
                    && self.cx.iface(*d).is_some_and(|i| i.span == span)
            }
            _ => false,
        })
    }

    /// Keep, for each property of the literal `props` that has an untyped parameter in its value,
    /// the type the members of the expected union give it ([`Self::context_of`]).
    pub(super) fn note_union_context(&mut self, props: &[ast::ObjectProp], exp: Option<TyId>) {
        let mut members: Option<Vec<TyId>> = None;
        for p in props {
            let ast::ObjectProp::KeyValue(k, v) = p else {
                continue;
            };
            if !wants_context(v) {
                continue;
            }
            let u = self.hint(exp).filter(|t| self.cx.union_def(*t).is_some());
            let Some(u) = u else {
                // An earlier check of this literal may have expected another type.
                self.value_context.remove(&v.span);
                continue;
            };
            let members = match &members {
                Some(m) => m.clone(),
                None => members
                    .insert(self.members_left_by_literals(props, u))
                    .clone(),
            };
            match self.context_in(&members, k, v) {
                Some(t) => self.value_context.insert(v.span, t),
                None => self.value_context.remove(&v.span),
            };
        }
    }

    /// The type kept for the property value `v` ([`Self::note_union_context`]).
    pub(super) fn context_of(&self, v: &ast::Expr) -> Option<TyId> {
        self.value_context.get(&v.span).copied()
    }

    /// The type the union members `members` give property `k`, for its value `v`.
    fn context_in(&mut self, members: &[TyId], k: &ast::Ident, v: &ast::Expr) -> Option<TyId> {
        let mut found: Vec<TyId> = vec![];
        let mut nothing = None;
        for &m in members {
            let Some(t) = self.member_prop_ty(m, &k.name) else {
                continue;
            };
            nothing = nothing.or(self.cx.ty.nothing_of(t));
            let t = self.cx.ty.core(t).unwrap_or(t);
            // A property that is itself a union (`((n: number) => void) | string`).
            for t in self.cx.union_members(t).unwrap_or_else(|| vec![t]) {
                if !found.contains(&t) {
                    found.push(t);
                }
            }
        }
        let ast::ExprKind::Arrow { params, .. } = &strip_parens(v).kind else {
            return (!found.is_empty()).then(|| self.cx.union_with(&found, nothing, v.span));
        };
        if let Some(any) = found.iter().find(|t| self.cx.dynamic(**t).is_some()) {
            return Some(*any);
        }
        let required = (params.iter())
            .filter(|p| p.name.name != ast::METHOD_THIS && !p.rest && p.default.is_none())
            .count();
        let mut takes: Option<(Vec<TyId>, bool)> = None;
        let mut fns = vec![];
        for t in found {
            let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(t) else {
                continue;
            };
            if params.len() < required && !rest {
                continue;
            }
            let shape = (params.clone(), *rest);
            if takes.as_ref().is_some_and(|s| *s != shape) {
                return None;
            }
            takes = Some(shape);
            fns.push(t);
        }
        (!fns.is_empty()).then(|| self.cx.union_of(&fns, false, v.span))
    }

    /// The type of property `name` of union member `m`: a field's, an interface method's as a
    /// function, a record's values'.
    fn member_prop_ty(&mut self, m: TyId, name: &str) -> Option<TyId> {
        if let Some((_, v)) = self.record_args(m) {
            return Some(v);
        }
        if let Some(t) = self.cx.member_field_ty(m, name) {
            return Some(t);
        }
        let (d, args) = self.cx.iface_member(m)?;
        let j = (self.cx.iface(d)?.methods.iter()).position(|x| x.name == name)?;
        self.cx.method_fn_ty(d, &args, j)
    }
}

/// Has `v` a function with a parameter whose type only its place gives: the function itself, or
/// one in a branch, an array or an object literal?
pub(super) fn wants_context(v: &ast::Expr) -> bool {
    match &strip_parens(v).kind {
        ast::ExprKind::Arrow { params, .. } => (params.iter())
            .any(|p| p.ty.is_none() && p.default.is_none() && p.name.name != ast::METHOD_THIS),
        ast::ExprKind::Cond { then, els, .. } => wants_context(then) || wants_context(els),
        ast::ExprKind::Array(xs) => xs.iter().any(wants_context),
        ast::ExprKind::Object(ps) => ps.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(_, v) => wants_context(v),
            _ => false,
        }),
        _ => false,
    }
}
