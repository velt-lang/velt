//! Object literals with a spread checked as the type of a value beside them (`[known, c ? { a: 2,
//! ...n } : { a: 3 }]`, `[{ x: known }, { x: { a: 2, ...n } }]`, `c ? known : { a: 2, ...n }`): a
//! field that only the spread has is left out of that type without an error, where the object has it
//! in JavaScript. Where the program could see that (`crate::object_copies::left_out`), such a literal
//! is checked alone and keeps a type of its own beside the other's (#6115), as an element that is
//! itself such a literal always does (#5896).
//!
//! What a literal gives is read off its syntax against the other's type, in the branches of a
//! conditional, the fields of an object literal and the elements of an array literal: only the
//! spread values are checked (on a remembered trial), so a table of literals costs one walk.

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::body::narrow::Fact;
use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};
use crate::object_copies::Copy;

/// Which fields count as left out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fields {
    /// Those a spread gives: a written one that the type lacks is an error where it is checked.
    Spread,
    All,
}

/// The object literals in a value that lose fields, each with the type it is checked as.
type Leaves<'e> = Vec<(&'e ast::Expr, TyId)>;

impl FnCx<'_, '_> {
    /// Is `e`, checked as a `t` here, to have a type of its own instead (module docs), because a
    /// field that a spread gives an object literal in it would be left out? `at`: the literal, or
    /// what it is in, that the decision is for. When it is not, that is noted.
    pub(super) fn spread_apart(&mut self, e: &ast::Expr, t: TyId, at: Span) -> bool {
        let off = self.cx.object_copies.left_out.is_off() || self.cx.scopes[self.module].is_std;
        if off || !has_spread(e) {
            return false;
        }
        let lost = self.lost(e, t, Fields::Spread);
        if lost.is_empty() {
            return false;
        }
        if self.cx.object_copies.left_out.has_own(at) {
            return true;
        }
        for (e, to) in lost {
            let kept = self.field_names(to).unwrap_or_default();
            let mut gone = match &strip_parens(e).kind {
                ast::ExprKind::Object(props) => self.spread_names(props),
                _ => vec![],
            };
            gone.retain(|f| !kept.contains(f));
            (self.cx.object_copies.left_out).note(to, (kept, gone), at);
        }
        false
    }

    /// Does an object literal in `e`, which has a type of its own (`spread_apart`), have a field
    /// that `t` has none of?
    pub(super) fn own_field_lost(&mut self, e: &ast::Expr, t: TyId) -> bool {
        self.cx.object_copies.left_out.has_own(e.span) && !self.lost(e, t, Fields::All).is_empty()
    }

    /// Is `e` an object literal with a spread of an object that has a field `t` has none of?
    pub(super) fn spreads_more(&mut self, e: &ast::Expr, t: TyId) -> bool {
        let ast::ExprKind::Object(props) = &strip_parens(e).kind else {
            return false;
        };
        let spread = |p: &&ast::ObjectProp| matches!(p, ast::ObjectProp::Spread(_));
        props.iter().any(|p| spread(&p))
            && !(self.value_members(t).into_iter()).any(|m| self.holds_spreads(props, m))
    }

    fn lost<'e>(&mut self, e: &'e ast::Expr, t: TyId, which: Fields) -> Leaves<'e> {
        use ast::BinaryOp as B;
        match &strip_parens(e).kind {
            ast::ExprKind::Cond { then, els, .. } => {
                let mut out = self.lost(then, t, which);
                out.extend(self.lost(els, t, which));
                out
            }
            ast::ExprKind::Binary { op, lhs, rhs } => match op {
                B::And => self.lost(rhs, t, which),
                B::Or | B::Nullish => {
                    let mut out = self.lost(lhs, t, which);
                    out.extend(self.lost(rhs, t, which));
                    out
                }
                _ => vec![],
            },
            ast::ExprKind::Array(xs) => {
                let elems = self.value_members(t).into_iter();
                let elems: Vec<TyId> = elems.filter_map(|m| self.cx.ty.array_elem(m)).collect();
                Self::by_all(elems, |el| {
                    let mut out = vec![];
                    xs.iter().for_each(|x| out.extend(self.lost(x, el, which)));
                    out
                })
            }
            ast::ExprKind::Object(props) => {
                let members = self.value_members(t);
                // An `any`, or a record of any keys, holds every field.
                if (members.iter())
                    .any(|m| self.cx.dynamic(*m).is_some() || self.record_args(*m).is_some())
                {
                    return vec![];
                }
                Self::by_all(members, |m| self.fields_lost((e, props), m, which))
            }
            _ => vec![],
        }
    }

    /// What `lost` finds for each of `members`; nothing when one loses nothing.
    fn by_all<'e>(members: Vec<TyId>, mut lost: impl FnMut(TyId) -> Leaves<'e>) -> Leaves<'e> {
        let mut out = vec![];
        for m in members {
            let found = lost(m);
            if found.is_empty() {
                return vec![];
            }
            out.extend(found);
        }
        out
    }

    /// Which literals of `e`, an object literal of `props`, lose a field as an `m`?
    fn fields_lost<'e>(
        &mut self,
        (e, props): (&'e ast::Expr, &'e [ast::ObjectProp]),
        m: TyId,
        which: Fields,
    ) -> Leaves<'e> {
        let known = self.field_names(m).unwrap_or_default();
        let all = which == Fields::All;
        let mut out = vec![];
        let mut here = !self.holds_spreads(props, m);
        for p in props {
            match p {
                ast::ObjectProp::KeyValue(k, _) if crate::symbols::is_computed_key(k) => {}
                ast::ObjectProp::KeyValue(k, v) => match self.field_of(m, &k.name) {
                    Some((_, t)) => out.extend(self.lost(v, t, which)),
                    None => here |= all && !known.contains(&k.name),
                },
                ast::ObjectProp::Shorthand(k) => here |= all && !known.contains(&k.name),
                ast::ObjectProp::Method(f) => here |= all && !known.contains(&f.sig.name.name),
                ast::ObjectProp::Spread(_) => {}
            }
        }
        if here {
            out.push((e, m));
        }
        out
    }

    /// Is there an object literal with a spread among the values of `props`?
    pub(super) fn spreads_below(&self, props: &[ast::ObjectProp]) -> bool {
        (props.iter()).any(|p| matches!(p, ast::ObjectProp::KeyValue(_, v) if has_spread(v)))
    }

    /// Does no literal in an object literal of `props` lose a spread's field as an `m`?
    pub(super) fn keeps_spreads(&mut self, props: &[ast::ObjectProp], m: TyId) -> bool {
        self.holds_spreads(props, m)
            && props.iter().all(|p| match p {
                ast::ObjectProp::KeyValue(k, v) if !crate::symbols::is_computed_key(k) => {
                    match self.field_of(m, &k.name) {
                        Some((_, t)) => self.lost(v, t, Fields::Spread).is_empty(),
                        None => true,
                    }
                }
                _ => true,
            })
    }

    /// Does the object type `m` have the fields that the spreads among `props` give?
    fn holds_spreads(&mut self, props: &[ast::ObjectProp], m: TyId) -> bool {
        let known = self.field_names(m).unwrap_or_default();
        props.iter().all(|p| {
            let ast::ObjectProp::Spread(x) = p else {
                return true;
            };
            let Some(t) = self.spread_type(x) else {
                return true;
            };
            // A record may have any keys.
            self.record_args(t).is_none()
                && (self.field_names(t).unwrap_or_default().iter()).all(|f| known.contains(f))
        })
    }

    /// Are the branches of the conditional at `at` to keep types of their own: does `e`, or the other
    /// branch `first`, checked as a `t`, have fields from a spread that the other lacks? Each is
    /// asked where its facts hold.
    pub(super) fn branches_apart(
        &mut self,
        (e, facts): (&ast::Expr, &[Fact]),
        (first, first_facts, t): (&ast::Expr, &[Fact], TyId),
        at: Span,
    ) -> bool {
        if self.scoped(facts, |s| s.spread_apart(e, t, at)) {
            return true;
        }
        // `c ? { a: 2, ...n } : known`
        has_spread(first)
            && (self.scoped(facts, |s| s.remembered_type(e)))
                .is_some_and(|t| self.scoped(first_facts, |s| s.spread_apart(first, t, at)))
    }

    /// Are the branches of a conditional, checked as values of the types `t` and `u`, two members of the
    /// union `exp`? Then each stays the one it is: converted to the other's type it would lose what
    /// that lacks (`n > 0 ? { a: n, b: 1 } : { a: n }` as an `A | B`).
    pub(super) fn members_apart(&mut self, exp: TyId, t: TyId, u: TyId) -> bool {
        let members = self.value_members(exp);
        let object = |m: TyId| members.contains(&m) && self.cx.is_object_type(m);
        t != u && object(t) && object(u)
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

    /// The object literal at `span`, a `to`, has no place for the fields `lost` of what it spreads:
    /// a copy of the object JavaScript makes (#6344), refused as one where the program could see it.
    pub(super) fn note_lost_fields(&mut self, to: TyId, lost: Vec<(String, TyId)>, span: Span) {
        let off = lost.is_empty() || self.spread_read.rest || self.cx.scopes[self.module].is_std;
        if off || !self.cx.is_object_type(to) || self.cx.ty.has_error(to) {
            return;
        }
        let names = self.field_names(to).unwrap_or_default();
        let mut fields: Vec<(String, TyId)> = vec![];
        for n in &names {
            if let Some((_, t)) = self.field_of(to, n) {
                fields.push((n.clone(), t));
            }
        }
        fields.extend(lost);
        if fields
            .iter()
            .any(|f| self.cx.ty.has_error(f.1) || self.cx.has_type_params(f.1))
        {
            return;
        }
        let (d, args) = self.anon_def(&fields);
        let from = self.cx.ty.intern(TyKind::Adt(d, args));
        self.cx.object_copies.copies.push(Copy {
            from,
            to,
            fields: names,
            absent: vec![],
            span,
            source: None,
            fresh: true,
            in_order: false,
            generic: false,
            record: false,
            assign: false,
            literal: true,
            callees: vec![],
        });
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
    pub(super) fn spread_type(&mut self, x: &ast::Expr) -> Option<TyId> {
        let t = match self.peek_ty(x) {
            Some(t) => t,
            None => self.remembered_type(x)?,
        };
        Some(self.cx.ty.core(t).unwrap_or(t)).filter(|t| !self.cx.ty.has_error(*t))
    }

    /// The members of `t`, without `null` and `undefined`: of a union, or one type.
    fn value_members(&mut self, t: TyId) -> Vec<TyId> {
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
