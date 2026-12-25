//! `(u as M).f` where the union value `u` holds an instance of a class behind another member, a
//! class or an interface, and that class has the property `f` (`Read::Held` of cast_member.rs,
//! #5341): the value is tested for each such class and the property read there, as Node reads it,
//! with no conversion of the value to `M`.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyId, TyKind, UseMode};
use crate::js_protos::OBJECT_PROTO;

use super::cast_member::CastTest;

impl FnCx<'_, '_> {
    /// The property `prop` of `value`, held as a member whose read is a [`Read::Held`], as
    /// [`cast_member_value`](Self::cast_member_value) gives it.
    pub(super) fn held_field(
        &mut self,
        value: hir::Expr,
        target: TyId,
        prop: &ast::Ident,
        (t, mode): (TyId, Option<CastTest>),
        span: Span,
    ) -> hir::Expr {
        let m = value.ty;
        let never = self.cx.ty.never;
        let mut out = self.not_a_member(target, span);
        let (with, without) = self.field_holders(m, &prop.name);
        // One without the property gives `undefined`, where the read can hold that.
        let undefined = self.read_holds_undefined(t, mode);
        let lacking = without.into_iter().filter(|_| undefined);
        let reads = lacking.map(|h| (h, false));
        // (The last is tested first.)
        for (h, has) in reads.chain(with.into_iter().map(|h| (h, true))) {
            let Some((class, _)) = self.cx.class_of(h) else {
                continue;
            };
            let mut test = value.clone();
            set_place_mode(&mut test, UseMode::Borrow);
            let Some(cond) = self.class_test(test, class, span) else {
                continue;
            };
            let then = if has {
                let held = match h == m {
                    true => value.clone(),
                    false => self.mk(H::Downcast(Box::new(value.clone())), h, span),
                };
                let mark = self.cx.diags.len();
                let v = self.member_of(held, prop, Want::Borrow, span);
                if self.cx.diags.len() > mark {
                    // A private one, which no `target` has.
                    self.cx.diags.truncate(mark);
                    self.not_a_member(target, span)
                } else {
                    self.held_arm(Some(v), target, (t, mode), span)
                }
            } else {
                self.held_arm(None, target, (t, mode), span)
            };
            let ty = match then.ty == never {
                true => out.ty,
                false => then.ty,
            };
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(out),
            };
            out = self.mk(kind, ty, span);
        }
        out
    }

    /// `v`, what a value that is no `target` gives for the property (`None`: `undefined`), as the
    /// read gives it, or the assertion's `TypeError` where the read can't hold it.
    pub(super) fn held_arm(
        &mut self,
        v: Option<hir::Expr>,
        target: TyId,
        (t, mode): (TyId, Option<CastTest>),
        span: Span,
    ) -> hir::Expr {
        let v = match v {
            Some(v) => self.held_prop_value(v, t, mode),
            None => (self.read_holds_undefined(t, mode))
                .then(|| self.cast_member_value(None, t, mode, span)),
        };
        v.unwrap_or_else(|| self.not_a_member(target, span))
    }

    /// The panic of a value that is no `target`.
    pub(super) fn not_a_member(&mut self, target: TyId, span: Span) -> hir::Expr {
        let name = self.cx.display(target);
        let msg = format!("TypeError: type assertion failed: the value is not of type `{name}`");
        let msg = self.str_lit(&msg, span);
        self.intrinsic(hir::Intrinsic::Panic, vec![msg], self.cx.ty.never, span)
    }

    /// Can a read of a field of type `t`, used as `mode`, give `undefined`?
    fn read_holds_undefined(&self, t: TyId, mode: Option<CastTest>) -> bool {
        match mode {
            Some(CastTest::Number) => self.cx.ty.is_float(t),
            Some(_) => true,
            None => (self.cx.ty.nothing_of(t)).is_some_and(|n| n.has_undefined()),
        }
    }

    /// A property's value `v` as the read gives it: of its own type, or a string, number or
    /// boolean converted. `None` for another type, where a conversion could copy what a later write
    /// is meant for.
    fn held_prop_value(
        &mut self,
        v: hir::Expr,
        t: TyId,
        mode: Option<CastTest>,
    ) -> Option<hir::Expr> {
        let to = match mode {
            Some(CastTest::Truthy) => return Some(self.truthy(v)),
            Some(CastTest::AsIs) => self.as_is_ty(t),
            Some(CastTest::Any) => {
                let span = v.span;
                return Some(self.cast_member_value(Some(v), t, mode, span));
            }
            Some(CastTest::Number) | None => t,
        };
        let same = v.ty == to || self.cx.ty.opt_payload(to) == Some(v.ty);
        let plain = self.is_plain_value(v.ty);
        if !same && !plain {
            return None;
        }
        // The one object, also out of a branch and as the option it is wanted as: no copy of it.
        let v = match plain {
            true => v,
            false => self.share_if_place(v),
        };
        self.try_coerce(v, to).ok()
    }

    /// Is `t` a string, a number, a boolean, or a union of those, also with `null` or `undefined`?
    fn is_plain_value(&mut self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        if let Some(members) = self.cx.union_members(t) {
            return members.into_iter().all(|m| self.is_plain_value(m));
        }
        let ty = &self.cx.ty;
        t == ty.str_ || t == ty.bool_ || ty.is_numeric(t) || self.cx.lit_value(t).is_some()
    }

    /// The classes a value held as `m` may be of: `m` itself and those that inherit from it, or
    /// those that implement the interface `m`. Not generic ones, whose arguments aren't known.
    pub(super) fn classes_held(&mut self, m: TyId) -> Vec<TyId> {
        let (class, iface) = match *self.cx.ty.kind(m) {
            TyKind::Dyn(i, _) if self.cx.dynamic(m).is_none() => (None, Some(i)),
            _ => (self.cx.class_of(m).map(|c| c.0), None),
        };
        let mut out: Vec<TyId> = class.map(|_| m).into_iter().collect();
        if class.is_none() && iface.is_none() {
            return out;
        }
        for d in (0..self.cx.info.len() as u32).map(hir::DefId) {
            let Some(a) = self.cx.adt(d) else { continue };
            let holds = a.generics.len() == 0
                && !self.cx.scopes[a.module].is_std
                && match (class, iface) {
                    (Some(c), _) => c != d && self.cx.class_extends(d, c),
                    (_, Some(i)) => self.implements(d, i),
                    _ => false,
                };
            if holds {
                out.push(self.cx.ty.intern(TyKind::Adt(d, vec![])));
            }
        }
        out
    }

    /// The classes a value held as `m` may be of: those that have a field or a getter `name`, and
    /// those that have no property of that name (none where one has a method of it, or a class
    /// that inherits from one isn't known here). Of each, not those that inherit from another.
    pub(super) fn field_holders(&mut self, m: TyId, name: &str) -> (Vec<TyId>, Vec<TyId>) {
        let all = self.classes_held(m);
        let has = |s: &mut Self, h: TyId| s.field_of(h, name).is_some() || s.has_getter(h, name);
        let (with, mut without): (Vec<_>, Vec<_>) = all.into_iter().partition(|&h| has(self, h));
        let known: Vec<_> = (with.iter().chain(&without))
            .filter_map(|&h| self.cx.class_of(h).map(|c| c.0))
            .collect();
        if OBJECT_PROTO.contains(&name)
            || without.iter().any(|&h| self.is_method_value(h, name))
            || self.has_other_subclass(&known)
        {
            without.clear();
        }
        (self.top_classes(with), self.top_classes(without))
    }

    /// Does a class that is none of `known` inherit from one of them: a generic one or one of
    /// std's, which [`classes_held`](Self::classes_held) leaves out?
    fn has_other_subclass(&self, known: &[hir::DefId]) -> bool {
        let all = (0..self.cx.info.len() as u32).map(hir::DefId);
        let mut others = all.filter(|d| self.cx.adt(*d).is_some() && !known.contains(d));
        others.any(|d| known.iter().any(|&k| self.cx.class_extends(d, k)))
    }

    /// `all`, classes, but for those that inherit from another of them.
    pub(super) fn top_classes(&mut self, all: Vec<TyId>) -> Vec<TyId> {
        let classes: Vec<_> = (all.iter())
            .filter_map(|&h| self.cx.class_of(h).map(|c| c.0))
            .collect();
        let inherits =
            |c: hir::DefId| (classes.iter()).any(|&b| b != c && self.cx.class_extends(c, b));
        (all.iter().zip(&classes))
            .filter(|(_, &c)| !inherits(c))
            .map(|(&h, _)| h)
            .collect()
    }

    /// Is `m` a class or an interface, whose values may be of other classes?
    pub(super) fn is_held_object(&self, m: TyId) -> bool {
        let iface = matches!(self.cx.ty.kind(m), TyKind::Dyn(..)) && self.cx.dynamic(m).is_none();
        iface || self.is_class_ty(m)
    }
}
