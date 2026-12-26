//! What is done with a value of a union, done with the member it holds (#6344): a match on the
//! member, each arm the same expression with a variable of the member's type in the value's place.
//! A write of a field every member has is one (`union_write.rs`), and here are the spread of a
//! union of object types and its keys:
//!
//! ```ts
//! const w = { ...u, z: 1 };     // u: A | B: an A or a B, with a z
//! Object.keys(u); for (const k in u) …; Object.values(u); Object.entries(u);
//! ```
//!
//! The value is read once, before the arms, and only one arm runs, so what else the expression
//! evaluates happens once, after it. Where JavaScript evaluates something before the value (a
//! property written before the spread), that must be a value nothing can change. One union a
//! literal: a literal of n of them would be checked 2ⁿ times.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, LocalId, PatKind as P, TyId, UseMode};

use super::assign_paths::is_pure_value;

/// The most members of a union an expression is checked for.
const MOST_MEMBERS: usize = 8;

impl FnCx<'_, '_> {
    /// `{ ...u, … }` of a union `u` of object types: `None` when no spread of `props` is one, or
    /// two are.
    pub(super) fn union_spread(
        &mut self,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let mut found = None;
        for (i, p) in props.iter().enumerate() {
            let ast::ObjectProp::Spread(e) = p else {
                continue;
            };
            if self.union_of_objects(e).is_some() && found.replace((i, e)).is_some() {
                return None;
            }
        }
        let (at, e) = found?;
        let before = props[..at].iter().all(|p| match p {
            ast::ObjectProp::KeyValue(_, v) => is_pure_value(v),
            ast::ObjectProp::Shorthand(_) | ast::ObjectProp::Method(_) => true,
            ast::ObjectProp::Spread(e) => is_pure_value(e),
        });
        if !before {
            return None;
        }
        if self.may_be_missing(e) {
            return Some(self.spread_or_nothing(props, at, exp, span));
        }
        let mut props = props.to_vec();
        let members = (self.hint(exp)).and_then(|t| self.cx.union_members(t));
        Some(self.per_member(e, exp, span, |s, member| {
            // As a union, the literal is the member that was spread, where that has what it adds:
            // the first member it could be may lack a field of it.
            let own = members.as_ref().and_then(|ms| {
                let t = s.peek_ty(&member).filter(|t| ms.contains(t))?;
                let fields = s.field_names(t)?;
                written_keys(&props)
                    .all(|k| fields.contains(k))
                    .then_some(t)
            });
            let hint = if members.is_some() { own } else { exp };
            props[at] = ast::ObjectProp::Spread(member);
            let lit = synth(ast::ExprKind::Object(props.clone()), span);
            s.expr(&lit, hint, Want::Move)
        }))
    }

    /// Is the union `e` one that may be `null` or `undefined`?
    fn may_be_missing(&mut self, e: &ast::Expr) -> bool {
        let t = match self.peek_ty(e) {
            Some(t) => Some(t),
            None => self.remembered_type(e),
        };
        t.is_none_or(|t| self.cx.ty.core(t).is_some_and(|c| c != t))
    }

    /// The literal of `props` where the union spread at `at` may be missing, which spreads nothing
    /// then: a match on whether it is there.
    fn spread_or_nothing(
        &mut self,
        props: &[ast::ObjectProp],
        at: usize,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let mut props = props.to_vec();
        let ast::ObjectProp::Spread(e) = props[at].clone() else {
            unreachable!("ICE: a spread is asked for")
        };
        let u = self.expr(&e, None, Want::Borrow);
        // Without a `null` it reads as one that is there, or has an error of its own.
        let there = self.cx.ty.core(u.ty).unwrap_or(u.ty);
        let mode = match is_place(&u) {
            true => UseMode::Borrow,
            false => UseMode::Move,
        };
        let name = format!("<union spread {}>", span.lo);
        let l = self.hidden_name(&name, there, span);
        props[at] = ast::ObjectProp::Spread(ident(&name, e.span));
        let with = synth(ast::ExprKind::Object(props.clone()), span);
        let with = self.expr(&with, exp, Want::Move);
        let bound = self.pat(P::Binding(l, mode), there, span);
        let arm = |pat, body| hir::Arm {
            pat,
            guard: None,
            body,
        };
        let arms = match there == u.ty {
            true => vec![arm(bound, with)],
            false => {
                props.remove(at);
                let without = synth(ast::ExprKind::Object(props), span);
                let without = self.expr(&without, exp, Want::Move);
                let there = self.present_pat(bound, u.ty, span);
                vec![
                    arm(there, with),
                    arm(self.pat(P::Wildcard, u.ty, span), without),
                ]
            }
        };
        self.joined(u, arms, exp, span)
    }

    /// `callee(u)` of a union `u` of object types, for `Object.keys` and what lists as it does.
    pub(super) fn union_listed(
        &mut self,
        callee: &ast::Expr,
        arg: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        self.union_of_objects(arg)?;
        // `Object.keys(undefined)` throws, and TypeScript refuses it.
        if self.may_be_missing(arg) {
            return None;
        }
        Some(self.per_member(arg, None, span, |s, member| {
            let call = synth(
                ast::ExprKind::Call {
                    callee: Box::new(callee.clone()),
                    type_args: vec![],
                    args: vec![member],
                    optional: false,
                },
                span,
            );
            s.expr(&call, None, Want::Move)
        }))
    }

    /// The type of `e` when it is a union of object types, none of them a class, an interface or a
    /// record.
    fn union_of_objects(&mut self, e: &ast::Expr) -> Option<TyId> {
        let t = self.spread_type(e)?;
        self.cx.union_def(t)?;
        let members = self.cx.union_members(t)?;
        let objects = members.len() <= MOST_MEMBERS
            && (members.iter())
                .all(|m| self.cx.is_object_type(*m) && self.record_args(*m).is_none());
        objects.then_some(t)
    }

    /// `f` of a variable of each member of the union `e`, as a match on the one it holds (`joined`).
    fn per_member(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
        mut f: impl FnMut(&mut Self, ast::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let u = self.expr(e, None, Want::Borrow);
        if self.cx.union_def(u.ty).is_none() {
            // It reads as one member here, or has an error of its own.
            let l = self.hidden_name(&format!("<union value {}>", span.lo), u.ty, span);
            let stmt = hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: l,
                    init: Some(u),
                },
                span,
            };
            let v = f(self, ident(&format!("<union value {}>", span.lo), e.span));
            return self.with_lets(vec![stmt], v);
        }
        let arms = self.member_arms(&u, span, |s, name| f(s, ident(name, e.span)));
        self.joined(u, arms, exp, span)
    }

    /// The match of `arms` on `u`, of the type `exp` where that is a union, else the arms' own, or
    /// their union.
    fn joined(
        &mut self,
        u: hir::Expr,
        mut arms: Vec<hir::Arm>,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let mut tys: Vec<TyId> = vec![];
        for a in &arms {
            let t = self.cx.widened(a.body.ty);
            for t in self.cx.union_members(t).unwrap_or_else(|| vec![t]) {
                if !self.cx.ty.is_bottom(t) && !tys.contains(&t) {
                    tys.push(t);
                }
            }
        }
        let hint = self.hint(exp).filter(|t| self.cx.union_def(*t).is_some());
        let ty = match (&tys[..], hint) {
            ([], _) => self.cx.ty.error,
            ([t], _) => *t,
            (_, Some(t)) => t,
            _ => self.cx.union_of(&tys, false, span),
        };
        for a in &mut arms {
            let none = self.error_expr(span);
            let body = std::mem::replace(&mut a.body, none);
            a.body = self.coerce(body, ty);
        }
        let kind = H::Match {
            scrutinee: Box::new(u),
            arms,
        };
        self.mk(kind, ty, span)
    }

    /// The arms of a match on the union `u`, one a member, each with the body `f` gives for the name
    /// of the variable the member is bound to.
    pub(super) fn member_arms(
        &mut self,
        u: &hir::Expr,
        span: Span,
        mut f: impl FnMut(&mut Self, &str) -> hir::Expr,
    ) -> Vec<hir::Arm> {
        let Some((def, _)) = self.cx.union_def(u.ty) else {
            return vec![];
        };
        let mode = match is_place(u) {
            true => UseMode::Borrow,
            false => UseMode::Move,
        };
        let members = self.cx.union_members(u.ty).unwrap_or_default();
        let mut arms = vec![];
        for (v, m) in members.into_iter().enumerate() {
            let bound = format!("<union member {} {v}>", span.lo);
            let b = self.hidden_name(&bound, m, span);
            let body = f(self, &bound);
            let bind = hir::Pat {
                kind: P::Binding(b, mode),
                ty: m,
                span,
            };
            arms.push(hir::Arm {
                pat: hir::Pat {
                    kind: P::Variant {
                        def,
                        variant: v as u32,
                        args: vec![bind],
                    },
                    ty: u.ty,
                    span,
                },
                guard: None,
                body,
            });
        }
        arms
    }

    /// A local named `name` in the innermost scope, so synthesized code can name it.
    pub(super) fn hidden_name(&mut self, name: &str, ty: TyId, span: Span) -> LocalId {
        let l = self.new_local(name, ty, false, span, LocalKind::Temp);
        let scope = self.f.scopes.last_mut().expect("ICE: no scope");
        scope.names.insert(name.to_string(), l);
        l
    }
}

/// The keys written in an object literal of `props`.
fn written_keys(props: &[ast::ObjectProp]) -> impl Iterator<Item = &String> {
    props.iter().filter_map(|p| match p {
        ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => Some(&k.name),
        ast::ObjectProp::Method(f) => Some(&f.sig.name.name),
        ast::ObjectProp::Spread(_) => None,
    })
}

/// A synthesized expression of `kind`.
pub(super) fn synth(kind: ast::ExprKind, span: Span) -> ast::Expr {
    ast::Expr {
        kind,
        span,
        id: ast::NodeId(u32::MAX),
    }
}

/// The variable `name`.
pub(super) fn ident(name: &str, span: Span) -> ast::Expr {
    synth(
        ast::ExprKind::Ident(ast::Ident {
            name: name.to_string(),
            span,
        }),
        span,
    )
}
