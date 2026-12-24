//! `x instanceof C` and `x instanceof Promise` where `x` is of a type parameter, or of a union
//! with one among its members (`T | Promise<T>`): the type argument may hold an instance too
//! (`T = number | Promise<number>`), so such a member's value is asked, per instantiation, as
//! `typeof` asks it (`typeof_member.rs`). Where the test holds, TypeScript has `Promise<T> |
//! (T & Promise<any>)`: read here as the promise or the class tested for, converted from the
//! member's value, or as an `any` where no one type says what is read.

use velt_common::Span;
use velt_syntax::ast;

use super::downcast::{instance_leaf, Instance};
use super::typeof_member::bind_payload;
use crate::body::narrow::Fact;
use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, LocalId, TyId, TyKind, UseMode};

/// What an `instanceof` tests for.
#[derive(Clone, Copy)]
pub(crate) enum Tested {
    /// The built-in promise type, which is no class in Velt.
    Promise,
    Class(DefId),
}

impl FnCx<'_, '_> {
    /// The members of `u` (itself, when it is no union), and whether one is known only per
    /// instantiation.
    fn open_members(&mut self, u: TyId) -> (Vec<TyId>, bool) {
        let members = self.cx.union_members(u).unwrap_or_else(|| vec![u]);
        let open = members.iter().any(|&m| self.per_instance(m));
        (members, open && self.any_ty().is_some())
    }

    /// How a value of the fixed type `t` relates to `what`.
    fn tested_kind(&mut self, t: TyId, what: Tested) -> Result<Instance, ()> {
        match what {
            Tested::Class(class) => self.instance_kind(t, class),
            Tested::Promise if self.cx.ty.promise_payload(t).is_some() => Ok(Instance::Yes),
            Tested::Promise => Ok(Instance::No),
        }
    }

    /// The test of `s` for `what` (module docs): a `match` whose arms are constants, or the test
    /// of the value itself for a member known only per instantiation. `Err` gives `s` back when
    /// it has no such member; `Ok(None)` after an error.
    pub(super) fn open_instance_test(
        &mut self,
        s: hir::Expr,
        what: Tested,
        span: Span,
    ) -> Result<Option<hir::Expr>, hir::Expr> {
        let core = self.cx.ty.core(s.ty).unwrap_or(s.ty);
        if !self.open_members(core).1 {
            return Err(s);
        }
        let mut arms = vec![];
        let arm = |pat, body| hir::Arm {
            pat,
            guard: None,
            body,
        };
        for (mut pat, t) in self.member_patterns(s.ty, span) {
            let Some(t) = t else {
                arms.push(arm(pat, self.bool_lit(false, span)));
                continue;
            };
            if self.per_instance(t) {
                let b = self.new_local("<member>", t, false, span, LocalKind::Bind);
                if !bind_payload(&mut pat, t, b) {
                    return Err(s);
                }
                let v = self.mk(H::Local(b, UseMode::Borrow), t, span);
                let Ok(v) = self.generic_as_any(v) else {
                    return Err(s);
                };
                let test = match what {
                    Tested::Promise => {
                        let b = self.cx.ty.bool_;
                        Some(self.intrinsic(Intrinsic::AnyIsPromise, vec![v], b, span))
                    }
                    Tested::Class(class) => self.class_test(v, class, span),
                };
                let Some(test) = test else {
                    return Ok(None);
                };
                arms.push(arm(pat, test));
                continue;
            }
            let same = match (self.tested_kind(t, what), what) {
                (Ok(Instance::Maybe(_)), Tested::Class(class)) => {
                    let leaf = instance_leaf(pat.clone(), class);
                    arms.push(arm(leaf, self.bool_lit(true, span)));
                    false
                }
                (Ok(kind), _) => kind == Instance::Yes,
                (Err(()), Tested::Class(class)) => {
                    self.undetermined_args(t, class, span);
                    return Ok(None);
                }
                (Err(()), Tested::Promise) => false,
            };
            arms.push(arm(pat, self.bool_lit(same, span)));
        }
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        Ok(Some(self.mk(kind, self.cx.ty.bool_, span)))
    }

    /// `x instanceof Promise`: tests for the promise member of a union (a promise type is
    /// always one, anything else never).
    pub(super) fn promise_test(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        if self.cx.ty.is_bottom(s.ty) {
            return self.bottom_operand(vec![], s, span);
        }
        // An `any`, `unknown` or `object` holds a promise when its table is a promise's (#924).
        if self.cx.dynamic(s.ty).is_some() {
            let b = self.cx.ty.bool_;
            return self.intrinsic(hir::Intrinsic::AnyIsPromise, vec![s], b, span);
        }
        let s = match self.open_instance_test(s, Tested::Promise, span) {
            Ok(test) => return test.unwrap_or_else(|| self.error_expr(span)),
            Err(s) => s,
        };
        let pred = |cx: &Ctx, t: TyId| cx.ty.promise_payload(t).is_some();
        let inner = self.cx.ty.core(s.ty).unwrap_or(s.ty);
        // A value of one type that is not a promise (`5 instanceof Promise`).
        let single = (self.cx.union_def(inner).is_none() && !pred(self.cx, inner))
            .then(|| self.cx.display(s.ty));
        let test = self.type_test(s, &pred, &|_| false, span);
        if let Some(what) = test.never_msg {
            self.cx.err(
                format!(
                    "this `instanceof` test is always false: no member of {what} is a `Promise`"
                ),
                span,
            );
        } else if let Some(t) = single {
            self.cx.err(
                format!("this `instanceof` test is always false: `{t}` is not a `Promise`"),
                span,
            );
        }
        test.expr
    }

    /// The facts of [`Self::open_instance_test`] on `e`, a local or a field path: where it holds, the members that
    /// may be an instance, read as [`Self::tested_view`]; where it fails, those that may be none.
    /// `None` for a value without a member known only per instantiation.
    pub(crate) fn open_instance_facts(
        &mut self,
        e: &ast::Expr,
        what: Tested,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let (l, nullable, u) = match self.local_with_members(e) {
            Some(x) => x,
            None => {
                let (token, nullable, u, _) = self.field_with_members(e)?;
                (token, nullable, u)
            }
        };
        let (members, open) = self.open_members(u);
        if !open {
            return None;
        }
        let (mut yes, mut no, mut fixed) = (vec![], vec![], vec![]);
        for (i, &m) in members.iter().enumerate() {
            let kind = match self.per_instance(m) {
                true => None,
                false => Some(self.tested_kind(m, what).unwrap_or(Instance::No)),
            };
            if kind != Some(Instance::No) {
                yes.push(i as u32);
            }
            if kind != Some(Instance::Yes) {
                no.push(i as u32);
            }
            match kind {
                Some(Instance::Yes) => fixed.push(m),
                Some(Instance::Maybe(t)) => fixed.push(t),
                _ => {}
            }
        }
        let view = self.tested_view(what, &fixed)?;
        let (mut t, mut f) = (vec![], vec![]);
        if self.cx.union_def(u).is_some() {
            t.push(Fact::Members(l, yes));
            f.push(Fact::Members(l, no));
        }
        if nullable {
            t.push(Fact::NonNull(l));
        }
        t.push(Fact::Class(l, view));
        Some((t, f))
    }

    /// The type a value that passed the test is read as, `fixed` being what its other members
    /// that may pass it are then: the class, when it has no type parameters, or the one type in
    /// `fixed`; an `any` otherwise.
    fn tested_view(&mut self, what: Tested, fixed: &[TyId]) -> Option<TyId> {
        if let Tested::Class(class) = what {
            if self.cx.adt(class)?.generics.len() == 0 {
                return Some(self.cx.ty.intern(TyKind::Adt(class, vec![])));
            }
        }
        match (fixed, what) {
            ([one], Tested::Promise) => Some(*one),
            ([one], Tested::Class(c)) if self.cx.class_of(*one).is_some_and(|(d, _)| d == c) => {
                Some(*one)
            }
            _ => self.any_ty(),
        }
    }

    /// `e`, a read of local or field token `l`, as the class or promise `target` it is narrowed
    /// to ([`Self::open_instance_facts`]): a member known only per instantiation converted from
    /// its value, checked. `Err` gives `e` back otherwise.
    pub(super) fn open_instance_view(
        &mut self,
        l: LocalId,
        e: hir::Expr,
        target: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let instance =
            self.cx.class_of(target).is_some() || self.cx.ty.promise_payload(target).is_some();
        if !instance || !self.open_members(e.ty).1 {
            return Err(e);
        }
        if self.cx.union_def(e.ty).is_none() {
            return self.instance_from_any(e, target);
        }
        let live = self.allowed_members(l);
        self.map_members_in(e, target, live, &mut |s, value| {
            if value.ty == target {
                return Some(value);
            }
            if s.per_instance(value.ty) {
                return s.instance_from_any(value, target).ok();
            }
            if s.downcast_applies(value.ty, target) {
                let span = value.span;
                return Some(s.mk(H::Downcast(Box::new(value)), target, span));
            }
            s.downcast_applies(target, value.ty)
                .then(|| s.coerce(value, target))
        })
    }

    /// `e`, whose type is known only per instantiation, through an `any` as `target`. A variable
    /// read as a promise is asked first: false in most instantiations, whatever it holds, which
    /// are then compiled without the conversion (lowering's `promise_folded`).
    fn instance_from_any(&mut self, e: hir::Expr, target: TyId) -> Result<hir::Expr, hir::Expr> {
        let (span, ty) = (e.span, e.ty);
        let asked = match e.kind {
            H::Local(b, _) if self.cx.class_of(target).is_none() => {
                Some(self.mk(H::Local(b, UseMode::Borrow), ty, span))
            }
            _ => None,
        };
        let v = self.generic_as_any(e)?;
        let v = self.intrinsic(Intrinsic::AnyTo, vec![v], target, span);
        let Some(Ok(asked)) = asked.map(|a| self.generic_as_any(a)) else {
            return Ok(v);
        };
        let (b, never) = (self.cx.ty.bool_, self.cx.ty.never);
        let msg = self.str_lit("TypeError: the value is not a Promise", span);
        let kind = H::If {
            cond: Box::new(self.intrinsic(Intrinsic::AnyIsPromise, vec![asked], b, span)),
            then: Box::new(v),
            els: Box::new(self.intrinsic(Intrinsic::Panic, vec![msg], never, span)),
        };
        Ok(self.mk(kind, target, span))
    }

    /// The type `t` of local or field token `l` is read as by [`Self::open_instance_view`].
    pub(crate) fn open_instance_ty(&mut self, l: LocalId, t: TyId) -> Option<TyId> {
        let target = self.narrowed_class(l)?;
        self.cx.class_of(target)?;
        self.open_members(t).1.then_some(target)
    }

    /// A read of local `l`, narrowed by such a test, where its own type `exp` is expected
    /// (`return r` in a function giving a `T`): the value as it is, with no conversion.
    pub(crate) fn open_instance_whole(
        &mut self,
        l: LocalId,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let ty = self.local_ty(l);
        if exp != Some(ty) || want == Want::BorrowMut || self.narrowed_class(l).is_none() {
            return None;
        }
        let core = self.cx.ty.core(ty).unwrap_or(ty);
        if !self.open_members(core).1 || self.closure_assignment(l).is_some() {
            return None;
        }
        let mode = self.use_mode(ty, want);
        Some(self.mk(H::Local(l, mode), ty, span))
    }
}
