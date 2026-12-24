//! Object literals with a spread checked as the type of a value beside them (`[known, c ? { a: 2,
//! ...n } : { a: 3 }]`, `[{ x: known }, { x: { a: 2, ...n } }]`, `c ? known : { a: 2, ...n }`): a
//! field that only the spread has is left out of that type without an error, where the object has it
//! in JavaScript. Such a literal is checked alone and keeps a type of its own beside the other's
//! (#5896, #6115).
//!
//! What a literal gives is read off its syntax against the other's type, in the branches of a
//! conditional, the fields of an object literal and the elements of an array literal: only the
//! spread values are checked (on a remembered trial), so a table of literals costs one walk.

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::body::narrow::Fact;
use crate::body::FnCx;
use crate::hir::{self, TyId};

/// Which fields count as left out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fields {
    /// Those a spread gives: a written one that the type lacks is an error where it is checked.
    Spread,
    All,
}

impl FnCx<'_, '_> {
    /// Does `e`, checked as a `t`, leave out a field that a spread gives an object literal in it?
    pub(super) fn spread_lost(&mut self, e: &ast::Expr, t: TyId) -> bool {
        has_spread(e) && self.lost(e, t, Fields::Spread)
    }

    /// Does an object literal in `e` have a field that `t` has none of?
    pub(super) fn field_lost(&mut self, e: &ast::Expr, t: TyId) -> bool {
        self.lost(e, t, Fields::All)
    }

    fn lost(&mut self, e: &ast::Expr, t: TyId, which: Fields) -> bool {
        use ast::BinaryOp as B;
        match &strip_parens(e).kind {
            ast::ExprKind::Cond { then, els, .. } => {
                self.lost(then, t, which) || self.lost(els, t, which)
            }
            ast::ExprKind::Binary { op, lhs, rhs } => match op {
                B::And => self.lost(rhs, t, which),
                B::Or | B::Nullish => self.lost(lhs, t, which) || self.lost(rhs, t, which),
                _ => false,
            },
            ast::ExprKind::Array(xs) => {
                let members = self.members_of(t);
                let elems: Vec<TyId> = (members.iter())
                    .filter_map(|m| self.cx.ty.array_elem(*m))
                    .collect();
                !elems.is_empty()
                    && !(elems.iter()).any(|&el| !xs.iter().any(|x| self.lost(x, el, which)))
            }
            ast::ExprKind::Object(props) => {
                let members = self.members_of(t);
                // An `any`, or a record of any keys, holds every field.
                if (members.iter())
                    .any(|m| self.cx.dynamic(*m).is_some() || self.record_args(*m).is_some())
                {
                    return false;
                }
                !(members.iter()).any(|&m| self.holds_fields(props, m, which))
            }
            _ => false,
        }
    }

    /// Does the object type `m` have the fields of the literal `props`?
    fn holds_fields(&mut self, props: &[ast::ObjectProp], m: TyId, which: Fields) -> bool {
        let known = self.field_names(m).unwrap_or_default();
        props.iter().all(|p| match p {
            ast::ObjectProp::Spread(x) => {
                let Some(t) = self.spread_type(x) else {
                    return true;
                };
                // A record may have any keys.
                self.record_args(t).is_none()
                    && (self.field_names(t).unwrap_or_default().iter()).all(|f| known.contains(f))
            }
            ast::ObjectProp::KeyValue(k, v) => {
                if crate::symbols::is_computed_key(k) {
                    return true;
                }
                match self.field_of(m, &k.name) {
                    Some((_, t)) => !self.lost(v, t, which),
                    None => which == Fields::Spread || known.contains(&k.name),
                }
            }
            ast::ObjectProp::Shorthand(k) => which == Fields::Spread || known.contains(&k.name),
            ast::ObjectProp::Method(f) => {
                which == Fields::Spread || known.contains(&f.sig.name.name)
            }
        })
    }

    /// Does branch `e` of a conditional, or its other branch `first`, checked as a `t`, have fields
    /// from a spread that the other lacks? Each is asked where its facts hold.
    pub(super) fn branches_apart(
        &mut self,
        (e, facts): (&ast::Expr, &[Fact]),
        (first, first_facts, t): (&ast::Expr, &[Fact], TyId),
    ) -> bool {
        if self.scoped(facts, |s| s.spread_lost(e, t)) {
            return true;
        }
        // `c ? { a: 2, ...n } : known`
        has_spread(first)
            && (self.scoped(facts, |s| s.remembered_type(e)))
                .is_some_and(|t| self.scoped(first_facts, |s| s.spread_lost(first, t)))
    }

    /// Are the branches `a` and `b`, checked as values of these types, two members of the union
    /// `exp`, one with fields from a spread that the other lacks?
    pub(super) fn members_apart(
        &mut self,
        exp: TyId,
        (a, t): (&ast::Expr, TyId),
        (b, u): (&ast::Expr, TyId),
    ) -> bool {
        if t == u || !(has_spread(a) || has_spread(b)) {
            return false;
        }
        let members = self.members_of(exp);
        members.contains(&t)
            && members.contains(&u)
            && (self.spread_lost(a, u) || self.spread_lost(b, t))
    }

    /// `v ?? d` where `d`, checked alone, has fields that `v` lacks: both as their union.
    pub(super) fn join_apart(
        &mut self,
        v: hir::Expr,
        d: hir::Expr,
        span: Span,
    ) -> (hir::Expr, hir::Expr, TyId) {
        match self.both_known(v.ty, d.ty) {
            true => self.union_join(v, d, span),
            false => {
                let ty = v.ty;
                let d = self.coerce(d, ty);
                (v, d, ty)
            }
        }
    }

    /// The names of the fields the spreads among `props` give.
    pub(super) fn spread_names(&mut self, props: &[ast::ObjectProp]) -> Vec<String> {
        let mut out = vec![];
        for p in props {
            if let ast::ObjectProp::Spread(x) = p {
                let t = (self.spread_type(x)).filter(|t| self.record_args(*t).is_none());
                out.extend(t.and_then(|t| self.field_names(t)).unwrap_or_default());
            }
        }
        out
    }

    /// The type of `x` in `...x`, without its `null` and `undefined`: of a variable or path as it
    /// reads here, else on a remembered trial.
    fn spread_type(&mut self, x: &ast::Expr) -> Option<TyId> {
        let t = match self.peek_ty(x) {
            Some(t) => t,
            None => self.remembered_type(x)?,
        };
        Some(self.cx.ty.core(t).unwrap_or(t)).filter(|t| !self.cx.ty.has_error(*t))
    }

    /// Is `t`, or the elements of an array `t`, or a member of it, an object type?
    pub(super) fn holds_objects(&mut self, t: TyId) -> bool {
        (self.members_of(t).into_iter()).any(|m| match self.cx.ty.array_elem(m) {
            Some(el) => self.holds_objects(el),
            None => self.field_names(m).is_some(),
        })
    }

    /// The members of `t`, without `null` and `undefined`: of a union, or one type.
    fn members_of(&mut self, t: TyId) -> Vec<TyId> {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.cx.union_members(core).unwrap_or_else(|| vec![core])
    }
}

/// Is there an object literal with a spread among the values `e` may be, their fields and elements?
pub(super) fn has_spread(e: &ast::Expr) -> bool {
    match &strip_parens(e).kind {
        ast::ExprKind::Cond { then, els, .. } => has_spread(then) || has_spread(els),
        ast::ExprKind::Binary { op, lhs, rhs } => {
            use ast::BinaryOp as B;
            matches!(op, B::And | B::Or | B::Nullish) && (has_spread(lhs) || has_spread(rhs))
        }
        ast::ExprKind::Array(xs) => xs.iter().any(has_spread),
        ast::ExprKind::Object(props) => props.iter().any(|p| match p {
            ast::ObjectProp::Spread(_) => true,
            ast::ObjectProp::KeyValue(_, v) => has_spread(v),
            _ => false,
        }),
        _ => false,
    }
}
