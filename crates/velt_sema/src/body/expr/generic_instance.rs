//! `x instanceof C` and `x instanceof Promise` where `x` is of a type parameter, or of a union
//! with one among its members (`T | Promise<T>`): the type argument may hold an instance too
//! (`T = number | Promise<number>`), so such a member's value is asked, per instantiation, as
//! `typeof` asks it (`typeof_member.rs`). Where the test holds, the members written in the union
//! that pass it are what is left, as under `tsc`, and a value held in the type parameter is read
//! as one of them, converted and checked ([`FnCx::open_held_view`]). With none, it is read as the
//! class tested for, or as an `any` for a promise or a generic class.

use velt_common::Span;
use velt_syntax::ast;

use super::downcast::{instance_leaf, Instance};
use super::typeof_member::bind_payload;
use crate::body::narrow::Fact;
use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Ctx;
use crate::hir::{
    self, DefId, ExprKind as H, Intrinsic, LocalId, PatKind as P, TyId, TyKind, UseMode,
};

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

    /// The facts of [`Self::open_instance_test`] on `e`, a local or a field path whose members
    /// written in the type all fail it: a value that passes sits in a type parameter. `None`
    /// where some may pass: then the facts are those of these members, as without a type
    /// parameter ([`Self::open_held_view`] reads the value).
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
        let mut held = vec![];
        for (i, &m) in members.iter().enumerate() {
            if self.per_instance(m) {
                held.push(i as u32);
            } else if self.tested_kind(m, what) != Ok(Instance::No) {
                return None;
            }
        }
        let view = match what {
            Tested::Class(class) if self.cx.adt(class)?.generics.len() == 0 => {
                self.cx.ty.intern(TyKind::Adt(class, vec![]))
            }
            _ => self.any_ty()?,
        };
        let mut t = vec![];
        if self.cx.union_def(u).is_some() {
            t.push(Fact::Members(l, held));
        }
        if nullable {
            t.push(Fact::NonNull(l));
        }
        t.push(Fact::Class(l, view));
        Some((t, vec![]))
    }

    /// `e`, a read of local or field token `l` narrowed to its type parameters' members, as the
    /// class `target` ([`Self::open_instance_facts`]). `Err` gives `e` back otherwise.
    pub(super) fn open_instance_view(
        &mut self,
        l: LocalId,
        e: hir::Expr,
        target: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.cx.class_of(target).is_none() || !self.open_members(e.ty).1 {
            return Err(e);
        }
        if self.cx.union_def(e.ty).is_none() {
            return self.instance_from_any(e, target);
        }
        let live = self.allowed_members(l);
        self.map_members_in(e, target, live, &mut |s, value| {
            let open = s.per_instance(value.ty);
            open.then(|| s.instance_from_any(value, target).ok())?
        })
    }

    /// Is `l`, of union type `u`, narrowed to classes or promises, its type parameters' members
    /// left out: by an `instanceof`, which a value held in one of those passes too? The members
    /// left and those.
    pub(super) fn open_held(&mut self, l: LocalId, u: TyId) -> Option<(Vec<TyId>, Vec<u32>)> {
        self.cx.union_def(u)?;
        let left = self.allowed_members(l).filter(|vs| !vs.is_empty())?;
        if self.holds_assigned_member(l) {
            return None;
        }
        let (members, open) = self.open_members(u);
        if !open {
            return None;
        }
        let kept: Vec<TyId> = left.iter().map(|v| members[*v as usize]).collect();
        let instances = kept.iter().all(|&m| {
            !self.per_instance(m)
                && (self.cx.class_of(m).is_some() || self.cx.ty.promise_payload(m).is_some())
        });
        if !instances {
            return None;
        }
        let live = (0..members.len() as u32)
            .filter(|i| left.contains(i) || self.per_instance(members[*i as usize]))
            .collect();
        Some((kept, live))
    }

    /// `e`, a read of the whole union local or field token `l` that is narrowed to some of its
    /// classes and promises, as those: a value held in a type parameter converted, checked.
    /// `Err` gives `e` back otherwise.
    pub(crate) fn open_held_view(
        &mut self,
        l: LocalId,
        e: hir::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some((kept, live)) = self.open_held(l, e.ty) else {
            return Err(e);
        };
        let class = self
            .narrowed_class(l)
            .filter(|&c| kept.iter().all(|&m| m == c || self.downcast_applies(m, c)));
        let target = match (class, kept.as_slice()) {
            (Some(c), _) => c,
            (None, [one]) => *one,
            _ => self.cx.union_of(&kept, false, e.span),
        };
        self.map_members_in(e, target, Some(live), &mut |s, value| {
            if value.ty == target {
                return Some(value);
            }
            if s.per_instance(value.ty) {
                return s.instance_from_any(value, target).ok();
            }
            if class.is_some() {
                let span = value.span;
                return Some(s.mk(H::Downcast(Box::new(value)), target, span));
            }
            Some(s.coerce(value, target))
        })
    }

    /// `e`, whose type is known only per instantiation, through an `any` as `target`: a class, a
    /// promise or a union of those. A variable is asked for it first: in an instantiation whose
    /// type can hold none, that is false whatever the value is, and the conversion is not
    /// compiled (lowering's `promise_folded`, `instance_folded`).
    fn instance_from_any(&mut self, e: hir::Expr, target: TyId) -> Result<hir::Expr, hir::Expr> {
        let (span, ty) = (e.span, e.ty);
        let asked = match e.kind {
            H::Local(b, _) => Some(self.mk(H::Local(b, UseMode::Borrow), ty, span)),
            _ => None,
        };
        let v = self.generic_as_any(e)?;
        let v = self.intrinsic(Intrinsic::AnyTo, vec![v], target, span);
        let Some(Ok(asked)) = asked.map(|a| self.generic_as_any(a)) else {
            return Ok(v);
        };
        let Some(test) = self.held_test(asked, target, span) else {
            return Ok(v);
        };
        let name = self.cx.display(target);
        let msg = format!("TypeError: the value held in a type parameter is not a `{name}`");
        let msg = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        let kind = H::If {
            cond: Box::new(test),
            then: Box::new(v),
            els: Box::new(self.intrinsic(Intrinsic::Panic, vec![msg], never, span)),
        };
        Ok(self.mk(kind, target, span))
    }

    /// Does the `any` `v` hold one of the classes `target` is, or, for promises, a promise?
    /// `None` for a mix of both.
    fn held_test(&mut self, v: hir::Expr, target: TyId, span: Span) -> Option<hir::Expr> {
        let members = (self.cx.union_members(target)).unwrap_or_else(|| vec![target]);
        if (members.iter()).all(|&m| self.cx.ty.promise_payload(m).is_some()) {
            let b = self.cx.ty.bool_;
            return Some(self.intrinsic(Intrinsic::AnyIsPromise, vec![v], b, span));
        }
        let any = v.ty;
        let mut alts = vec![];
        for m in members {
            let (class, _) = self.cx.class_of(m)?;
            alts.push(self.pat(P::InstanceOf(class), any, span));
        }
        let yes = match alts.len() {
            1 => alts.pop(),
            _ => Some(self.pat(P::Or(alts), any, span)),
        };
        Some(self.bool_match(v, yes, span))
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
        if exp != Some(ty) || want == Want::BorrowMut {
            return None;
        }
        let core = self.cx.ty.core(ty).unwrap_or(ty);
        if self.narrowed_class(l).is_none() && self.open_held(l, core).is_none() {
            return None;
        }
        if !self.open_members(core).1 || self.closure_assignment(l).is_some() {
            return None;
        }
        let mode = self.use_mode(ty, want);
        Some(self.mk(H::Local(l, mode), ty, span))
    }
}
