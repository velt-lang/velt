//! Type assertions that narrow (https://veltlang.com/docs/reference/types/ "Type assertions"): `x as T` with
//! `x: T | null` (or `| undefined`), `u as A` with `u` a union that has the member `A`, and
//! `u as A | B` (also with `| undefined`) with `u` a union that has those members and more, or
//! some of them (two unions that overlap: the value must be one of the members both have),
//! and a tuple as a tuple whose elements are each one of these (or an `any` as a static type).
//! `x as V` of a `U | undefined` where `U` and `V` differ only in `any` and `unknown`
//! (`Record<string, unknown>` and `Record<string, any>`) checks `x` present, then views it.
//! TypeScript trusts them; Velt checks them, as it checks `x!`: the value is `T`'s, or the
//! program panics (`type assertion failed: …`). A value of the wrong type never reads as `T`.
//!
//! In generic code, `x as T` of a `T | null` is checked only at instantiations where `T` has
//! no `null` of its own (at `T = U | null`, `T | null` is `U | null`); a union that has a type
//! parameter as a member converts the other members through `any` at run time (at
//! `T = unknown`, every value is a `T`). A sub-union of members that are other types
//! (`Ok<T> | Err` of an `Ok<T> | Err | Pend`) is checked as outside generic code.

use velt_common::Span;

use crate::body::places::{is_path, is_place, seen_place, set_place_mode};
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, Nothing, PatKind as P, TyId, TyKind, UseMode};
use crate::types::collect_params;

use super::union_coerce::outer_mode;

impl FnCx<'_, '_> {
    /// `h as target` when `target` is narrower than `h`'s type in one of the ways above, checked
    /// at run time; `Err(h)` otherwise.
    pub(super) fn narrowing_assertion(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let generic = |s: &Self, t: TyId| {
            let mut ps = vec![];
            collect_params(&s.cx.ty, t, &mut ps);
            !ps.is_empty()
        };
        if self.cx.ty.has_error(h.ty) {
            return Err(h);
        }
        let mut h = match self.tuple_assertion(h, target, span) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        // `src as () => T` of a `T | (() => T)`: the member is the function type that differs
        // only in what it throws (`fn_member_like`). One that throws more than the cast's type
        // keeps its own type, so what it throws is still caught or passed on: TypeScript's
        // assertion doesn't look at it.
        if let Some(m) = self.fn_member_like(h.ty, target) {
            let member = self.narrowing_assertion(h, m, span)?;
            return Ok(match self.try_coerce(member, target) {
                Ok(h) | Err(h) => h,
            });
        }
        if generic(self, h.ty) || generic(self, target) {
            if !self.param_union(h.ty) {
                // Members that are distinct types at every instantiation (`Ok<T> | Err`).
                h = match self.subunion_assertion(h, target, span) {
                    Ok(h) => return Ok(h),
                    Err(h) => h,
                };
            }
            if self.cx.ty.nothing_of(h.ty).is_none() && self.has_member(h.ty, target) {
                return self.member_assertion(h, target, span);
            }
            return self.param_present_assertion(h, target, span);
        }
        // `x as Record<string, any>` of a union with a record viewed with named members
        // (`crate::index_signatures`): the assertion to that member, as its record.
        let core = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        let view = self.cx.union_members(core).and_then(|ms| {
            ms.into_iter().find(|m| {
                self.cx
                    .record_view(*m)
                    .is_some_and(|(base, _)| base == target)
            })
        });
        if let Some(view) = view {
            return self
                .narrowing_assertion(h, view, span)
                .map(|h| self.unview(h));
        }
        let h = match self.subunion_assertion(h, target, span) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        let t = &self.cx.ty;
        if t.nothing_of(target).is_some() {
            return Err(h);
        }
        match (t.nothing_of(h.ty), t.core(h.ty)) {
            (Some(n), Some(core)) => {
                // `props as Record<string, any>` of a `Record<string, unknown> | undefined`
                // (#930): checked present, then the same value as the other view.
                let view = self.cx.same_but_any_unknown(core, target);
                if core != target && !view && !self.has_member(core, target) {
                    return Err(h);
                }
                let msg = format!(
                    "TypeError: type assertion failed: the value is {}",
                    n.word()
                );
                let present = self.checked_present(h, &msg, None, false, span);
                if present.ty == target {
                    return Ok(present);
                }
                if view {
                    return self.try_coerce(present, target);
                }
                self.member_assertion(present, target, span)
            }
            _ if self.has_member(h.ty, target) => self.member_assertion(h, target, span),
            _ => Err(h),
        }
    }

    /// `x as T & object` for an `x` whose type is the type parameter `T` (or `T | null`)
    /// without an `object` bound: sigx's `target as T & object` after a primitive test.
    /// `T & object` is `T` at an object type and `never` at a primitive, so the value is
    /// first `x as object`, checked at run time ([`param_as_object`](Self::param_as_object):
    /// a primitive is a `TypeError`), then that object as `T & object`. The value is shared,
    /// not copied. `Err(h)` for other casts.
    pub(super) fn param_as_object_part(
        &mut self,
        h: hir::Expr,
        target: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        use crate::any::Dynamic;
        let inner = self.cx.ty.opt_payload(h.ty).unwrap_or(h.ty);
        let hir::TyKind::Op(hir::TyOp::Intersect, parts) = self.cx.ty.kind(target).clone() else {
            return Err(h);
        };
        let mut objects = None;
        let mut rest = vec![];
        for p in parts {
            match self.cx.ty.kind(p) {
                hir::TyKind::Op(hir::TyOp::Intersect, ps) => rest.extend(ps.iter().copied()),
                _ => rest.push(p),
            }
        }
        rest.retain(|&p| match self.cx.dynamic(p) {
            Some(Dynamic::Object) => {
                objects = Some(p);
                false
            }
            _ => true,
        });
        let Some(object) = objects else {
            return Err(h);
        };
        if !matches!(self.cx.ty.kind(inner), hir::TyKind::Param(_))
            || rest.iter().any(|&p| p != inner)
        {
            return Err(h);
        }
        let boxed = self.param_as_object(h, object)?;
        self.coerce_dynamic(boxed, target, true)
    }

    /// The member of union `u` (or of what it holds besides `null`/`undefined`) that is the
    /// function type `target` but for what the two throw, when `target` itself is not one;
    /// `None` otherwise. Each written function type has its own error site (`() => T` written
    /// twice), and a check without error-set variables writes in what each site was found to
    /// throw (`throws::recheck`): a member stored a throwing function throws its error where the
    /// cast's own type throws nothing (sigx's `keyArg as () => KeyValue | Falsy`), as does one
    /// written `() => T throws E`.
    fn fn_member_like(&mut self, u: TyId, target: TyId) -> Option<TyId> {
        let core = self.cx.ty.core(u).unwrap_or(u);
        let members = self.cx.union_members(core)?;
        if members.contains(&target) {
            return None;
        }
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.cx.ty.kind(target).clone()
        else {
            return None;
        };
        let like = |s: &Self, m: TyId| match s.cx.ty.kind(m) {
            TyKind::FnPtr {
                params: p,
                ret: r,
                rest: x,
                ..
            } => *p == params && *r == ret && *x == rest,
            _ => false,
        };
        let found: Vec<TyId> = members.into_iter().filter(|m| like(self, *m)).collect();
        match found.as_slice() {
            [m] => Some(*m),
            _ => None,
        }
    }

    /// Is `target` a member of union `u`?
    fn has_member(&mut self, u: TyId, target: TyId) -> bool {
        self.cx
            .union_members(u)
            .is_some_and(|ms| ms.contains(&target))
    }

    /// Union value `h` as its member `target`: `match (h) { Target(v) => v, _ => panic }`.
    fn member_assertion(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let (Some((def, _)), Some(members)) =
            (self.cx.union_def(h.ty), self.cx.union_members(h.ty))
        else {
            return Err(h);
        };
        let Some(v) = members.iter().position(|m| *m == target) else {
            return Err(h);
        };
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let (sub, value) = if self.cx.lit_value(target).is_some() {
            let wild = hir::Pat {
                kind: P::Wildcard,
                ty: target,
                span,
            };
            (wild, self.lit_const(target, span))
        } else {
            let mode = if self.cx.is_copy(target) {
                UseMode::Copy
            } else if consume {
                UseMode::Move
            } else {
                UseMode::Borrow
            };
            let b = self.new_local("<asserted>", target, false, span, LocalKind::Bind);
            let bind = hir::Pat {
                kind: P::Binding(b, mode),
                ty: target,
                span,
            };
            let value = self.mk(H::Local(b, mode), target, span);
            (bind, self.share_borrowed(value))
        };
        let shown = self.cx.display(target);
        let msg = self.str_lit(
            &format!("TypeError: type assertion failed: the value is not of type `{shown}`"),
            span,
        );
        let never = self.cx.ty.never;
        let mut arms = vec![hir::Arm {
            pat: hir::Pat {
                kind: P::Variant {
                    def,
                    variant: v as u32,
                    args: vec![sub],
                },
                ty: h.ty,
                span,
            },
            guard: None,
            body: value,
        }];
        for (i, &m) in members.iter().enumerate() {
            if i != v && (self.instance_valued(m) || self.instance_valued(target)) {
                arms.push(self.member_as_dynamic(def, i, m, h.ty, target, consume, span));
            } else if i != v && self.sibling_ifaces(m, target) {
                arms.push(self.member_as_sibling(def, i, m, h.ty, target, consume, span));
            } else if i != v {
                // A member whose values are `target`'s too (a subclass, an implementing class,
                // a literal of it) or may be (a base class): assertion_overlaps.rs.
                let overlap = self.overlap_member_arm(def, i, m, h.ty, target, consume, span);
                arms.extend(overlap);
            }
        }
        arms.push(hir::Arm {
            pat: hir::Pat {
                kind: P::Wildcard,
                ty: h.ty,
                span,
            },
            guard: None,
            body: self.intrinsic(Intrinsic::Panic, vec![msg], never, span),
        });
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, target, span))
    }

    /// The arm of a [`member_assertion`](Self::member_assertion) in generic code for another
    /// member `m` (variant `i` of union `u`), where `m` or `target` is a type parameter: the
    /// value converted through `any`, checked at run time. At an instantiation where they
    /// are the same type, or `target` is `unknown`, every value of `m` passes, as in
    /// TypeScript (`T | string` as `T` at `T = unknown` of a string); `T | Mod<T>` as `Mod<T>`
    /// at `T = unknown` converts the `unknown` as `u as Mod<unknown>` does; at another
    /// instantiation a value of `m` is a `TypeError`.
    #[allow(clippy::too_many_arguments)]
    fn member_as_dynamic(
        &mut self,
        def: hir::DefId,
        i: usize,
        m: TyId,
        u: TyId,
        target: TyId,
        consume: bool,
        span: Span,
    ) -> hir::Arm {
        let mode = match (self.cx.is_copy(m), consume) {
            (true, _) => UseMode::Copy,
            (false, true) => UseMode::Move,
            (false, false) => UseMode::Borrow,
        };
        let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), m, span);
        let value = self.share_if_place(value);
        let body = match self.any_ty() {
            Some(any) => {
                let boxed = self.coerce(value, any);
                self.cast_dynamic(boxed, target)
            }
            None => self.error_expr(span),
        };
        let bind = hir::Pat {
            kind: P::Binding(b, mode),
            ty: m,
            span,
        };
        hir::Arm {
            pat: hir::Pat {
                kind: P::Variant {
                    def,
                    variant: i as u32,
                    args: vec![bind],
                },
                ty: u,
                span,
            },
            guard: None,
            body,
        }
    }

    /// The arm of a [`member_assertion`](Self::member_assertion) for another member `m`
    /// (variant `i` of union `u`), an interface the program has a type implementing along with
    /// interface `target` ([`Self::sibling_ifaces`]): the value tested for `target` at run time
    /// ([`Self::sibling_iface_cast`]), as Node keeps the object.
    #[allow(clippy::too_many_arguments)]
    fn member_as_sibling(
        &mut self,
        def: hir::DefId,
        i: usize,
        m: TyId,
        u: TyId,
        target: TyId,
        consume: bool,
        span: Span,
    ) -> hir::Arm {
        let mode = match consume {
            true => UseMode::Move,
            false => UseMode::Borrow,
        };
        let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), m, span);
        let value = self.share_if_place(value);
        let body = self.sibling_iface_cast(value, target, span);
        let bind = hir::Pat {
            kind: P::Binding(b, mode),
            ty: m,
            span,
        };
        hir::Arm {
            pat: hir::Pat {
                kind: P::Variant {
                    def,
                    variant: i as u32,
                    args: vec![bind],
                },
                ty: u,
                span,
            },
            guard: None,
            body,
        }
    }

    /// `u as V` where `V` (or `V | null`) is a union of some of union `u`'s members (or one of
    /// them, with `null`): `match (u) { A(a) => V.A(a), ..., _ => panic }`, through the option
    /// when `u` may be `null` or `undefined` and `V` may be that too.
    fn subunion_assertion(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let t = &self.cx.ty;
        let (from_n, to_n) = (t.nothing_of(h.ty), t.nothing_of(target));
        let from = t.core(h.ty).unwrap_or(h.ty);
        let to = t.core(target).unwrap_or(target);
        if let (Some(a), Some(b)) = (from_n, to_n) {
            if !a.within(b) {
                return Err(h);
            }
        }
        // `T | null` as `T`, and a union as one member, are the cases above.
        if to_n.is_none() && self.cx.union_def(to).is_none() {
            return Err(h);
        }
        let Some(have) = self.cx.union_members(from) else {
            return Err(h);
        };
        // The members both have: all of `to`'s (a sub-union), or some when the two overlap
        // (`keyArg as KeyValue` of a `string | (() => K)` as a `string | KeyTuple`, #379), which
        // tsc allows since the types are comparable. Either way the value must be one of them.
        // An overlap only where each member `to` adds is unrelated to every member `h` has (no
        // conversion either way), outside generic code: a related one (`{ a } | string` as
        // `{ a; b } | string`, `Box<T>` as `Box<number>`) is for the other assertions.
        let all = self.cx.union_members(to).unwrap_or_else(|| vec![to]);
        let want: Vec<TyId> = all.iter().copied().filter(|w| have.contains(w)).collect();
        if want.is_empty() || want.len() >= have.len() {
            return Err(h);
        }
        if want.len() < all.len() && !self.unrelated_extra(&all, &have, span) {
            return Err(h);
        }
        if let (Some(n), None) = (from_n, to_n) {
            // `u as A | B` of a `A | B | C | undefined`: a nothing stops as for `u!`.
            let msg = format!(
                "TypeError: type assertion failed: the value is {}",
                n.word()
            );
            let present = self.checked_present(h, &msg, None, false, span);
            return self.members_or_panic(present, to, &want, target, span);
        }
        if from_n.is_none() {
            let inner = self.members_or_panic(h, to, &want, target, span)?;
            return Ok(match to_n {
                // `A | null | undefined` is two options deep (`present_value`).
                Some(_) => self.present_value(inner, target, span),
                None => inner,
            });
        }
        // `match (u) { null => null, v => <v as V> }`.
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let mode = match consume {
            true => UseMode::Move,
            false => UseMode::Borrow,
        };
        let b = self.new_local("<some>", from, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), from, span);
        let Ok(inner) = self.members_or_panic(value, to, &want, target, span) else {
            return Err(h);
        };
        // (`to_n` is known here: a `null` value stays one, an `undefined` one too.)
        // A `u` that may be both is two options deep, `Some(Some(v))`, and so is `target`
        // (`x as string | null | undefined` of a `number | string | null | undefined`).
        let some = self.present_value(inner, target, span);
        let bind = self.pat(P::Binding(b, mode), from, span);
        let mut arms = vec![hir::Arm {
            pat: self.present_pat(bind, h.ty, span),
            guard: None,
            body: some,
        }];
        let nothings: &[Nothing] = match from_n {
            Some(Nothing::Both) => &[Nothing::Null, Nothing::Undefined],
            Some(Nothing::Undefined) => &[Nothing::Undefined],
            _ => &[Nothing::Null],
        };
        for &n in nothings {
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, h.ty, span),
                guard: None,
                body: self.nothing_value(n, target, span),
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, target, span))
    }

    /// Are the members of `all` that `have` lacks each unrelated to every one of `have` (neither
    /// converts to the other), with no type parameter on either side?
    fn unrelated_extra(&mut self, all: &[TyId], have: &[TyId], span: Span) -> bool {
        let generic = |s: &Self, t: TyId| {
            let mut ps = vec![];
            collect_params(&s.cx.ty, t, &mut ps);
            !ps.is_empty()
        };
        if all.iter().chain(have).any(|&t| generic(self, t)) {
            return false;
        }
        for &w in all.iter().filter(|w| !have.contains(w)) {
            for &s in have {
                if self.comparable(w, s, span) {
                    return false;
                }
            }
        }
        true
    }

    /// Union value `h` as `to`, which has the members `want` of `h`'s: each of those converts,
    /// any other member panics (`type assertion failed`, naming `shown`).
    fn members_or_panic(
        &mut self,
        h: hir::Expr,
        to: TyId,
        want: &[TyId],
        shown: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let name = self.cx.display(shown);
        let msg = format!("TypeError: type assertion failed: the value is not of type `{name}`");
        let never = self.cx.ty.never;
        self.map_members(h, to, &mut |s, value| match want.contains(&value.ty) {
            true => {
                let value = s.share_borrowed(value);
                s.try_coerce(value, to).ok()
            }
            false => {
                let m = s.str_lit(&msg, span);
                Some(s.intrinsic(Intrinsic::Panic, vec![m], never, span))
            }
        })
    }

    /// `x as T` with `x: T | undefined` (or `| null`) in generic code: the value, checked to be
    /// present where `T` has no such value (`type assertion failed`). Where `T` has one
    /// (`T = U | undefined`), the two types are the same and every value passes, as in
    /// TypeScript: `HoldsNull(T) || HoldsDynamic(T) ? (x ?? <the nothing as T>) : (x ?? panic)`,
    /// a condition known per instantiation, so lowering keeps one branch (hir_encodings.md). A `T`
    /// with only the other nothing (`T = U | null` of an `undefined`) cannot hold it: a
    /// `TypeError`.
    fn param_present_assertion(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let t = &self.cx.ty;
        let Some(core) = t.core(h.ty) else {
            return Err(h);
        };
        if core != target || !matches!(t.kind(core), hir::TyKind::Param(_)) {
            return Err(h);
        }
        // A value that is not a place (`m.get(k) as T`) is read once, from a temporary.
        let (ty, mut lets) = (h.ty, vec![]);
        let h = match is_place(&h) {
            true => h,
            false => {
                let tmp = self.new_local("<asserted>", ty, false, span, LocalKind::Temp);
                lets.push(hir::Stmt {
                    kind: hir::StmtKind::Let {
                        local: tmp,
                        init: Some(h),
                    },
                    span,
                });
                self.mk(H::Local(tmp, UseMode::Move), ty, span)
            }
        };
        let b = self.cx.ty.bool_;
        let probe = self.intrinsic(Intrinsic::NullAs, vec![], core, span);
        let option = self.intrinsic(Intrinsic::HoldsNull, vec![probe.clone()], b, span);
        // `T = unknown` holds both nothings.
        let dynamic = self.intrinsic(Intrinsic::HoldsDynamic, vec![probe], b, span);
        let cond = self.logic_op(false, option, dynamic, span);
        // `T`'s own nothing where it has that one (`T = U | undefined`); where it has the other
        // (`T = U | null` of an `undefined`), a `TypeError`, as `undefined as U | null` from
        // an `any` is: the value never changes.
        let mut own = |s: &mut Self, n: Nothing| match s.any_ty() {
            Some(any) => {
                let nothing = s.dynamic_nothing(n, any, span);
                s.cast_dynamic(nothing, core)
            }
            None => s.intrinsic(Intrinsic::NullAs, vec![], core, span),
        };
        let then = self.present_or(h.clone(), core, &mut own, span);
        let mut stop = |s: &mut Self, n: Nothing| {
            s.assertion_stop(&format!("the value is {}", n.word()), span)
        };
        let els = self.present_or(h, core, &mut stop, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let checked = self.mk(kind, core, span);
        if lets.is_empty() {
            return Ok(checked);
        }
        let block = hir::Block {
            stmts: lets,
            value: Some(Box::new(checked)),
            span,
        };
        Ok(self.mk(H::Block(block), core, span))
    }

    /// `match (h) { v => v, null => none(null) }` for an `h` of type `core | null`, and an arm
    /// for each nothing of a `core | null | undefined`.
    fn present_or(
        &mut self,
        h: hir::Expr,
        core: TyId,
        none: &mut dyn FnMut(&mut Self, Nothing) -> hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let consume = outer_mode(&h) == Some(UseMode::Move);
        let mode = match (self.cx.is_copy(core), consume) {
            (true, _) => UseMode::Copy,
            (false, true) => UseMode::Move,
            (false, false) => UseMode::Borrow,
        };
        let b = self.new_local("<asserted>", core, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), core, span);
        let bind = self.pat(P::Binding(b, mode), core, span);
        let mut arms = vec![hir::Arm {
            pat: self.present_pat(bind, h.ty, span),
            guard: None,
            body: value,
        }];
        for n in (self.cx.ty.nothing_of(h.ty).into_iter()).flat_map(Nothing::each) {
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, h.ty, span),
                guard: None,
                body: none(self, n),
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        self.mk(kind, core, span)
    }

    /// `t as [A, B]` with `t` a tuple of as many elements, each of which asserts (or converts)
    /// to its counterpart: `match (t) { (a, b) => (a as A, b as B) }`, element by element in
    /// order, each checked as alone.
    fn tuple_assertion(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let (hir::TyKind::Tuple(from), hir::TyKind::Tuple(to)) = (
            self.cx.ty.kind(h.ty).clone(),
            self.cx.ty.kind(target).clone(),
        ) else {
            return Err(h);
        };
        if from.len() != to.len() || from == to {
            return Err(h);
        }
        // An existing tuple is one value, as in Node: the result is its view
        // (tuple_view_cast.rs), not a copy, once its elements are checked as the assertion
        // checks them. Any other expression than a variable or a field path (an element, a
        // call's result) is evaluated once into a temporary first. Only a tuple literal is
        // built anew. Where the view can be made: a trial on a copy of the expression (the
        // types alone decide it, so the temporary's view below is made too).
        let viewable = !is_path(&h)
            && !matches!(h.kind, H::Tuple(_))
            && self.views_by_assertion(h.ty, target)
            && self.tuple_assertion_view(h.clone(), target).is_ok();
        if viewable {
            let ty = h.ty;
            let tmp = self.new_local("<asserted>", ty, false, span, LocalKind::Temp);
            let init = hir::Stmt {
                span,
                kind: hir::StmtKind::Let {
                    local: tmp,
                    init: Some(h),
                },
            };
            let mode = match self.cx.is_copy(ty) {
                true => UseMode::Copy,
                false => UseMode::Move,
            };
            let held = self.mk(H::Local(tmp, mode), ty, span);
            let Ok(v) = self.tuple_assertion(held, target, span) else {
                panic!("ICE: a tuple asserted as its view, then not viewable from a temporary");
            };
            let b = super::accessor_rmw::block(vec![init], Some(v), span);
            return Ok(self.mk(H::Block(b), target, span));
        }
        let view = match is_path(&h) {
            true => self.tuple_assertion_view(h.clone(), target).ok(),
            false => None,
        };
        let mut h = h;
        if view.is_some() {
            set_place_mode(&mut h, UseMode::Borrow);
        }
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let (mut pats, mut elems) = (vec![], vec![]);
        for (&f, &t) in from.iter().zip(&to) {
            let mode = match (self.cx.is_copy(f), consume) {
                (true, _) => UseMode::Copy,
                (false, true) => UseMode::Move,
                (false, false) => UseMode::Borrow,
            };
            let b = self.new_local("<element>", f, false, span, LocalKind::Bind);
            pats.push(hir::Pat {
                kind: P::Binding(b, mode),
                ty: f,
                span,
            });
            let value = self.mk(H::Local(b, mode), f, span);
            let Ok(e) = self.element_assertion(value, t, span) else {
                // An element no assertion here checks (`object` as a class): the view's
                // conversion of it checks it.
                return view.ok_or(h);
            };
            elems.push(e);
        }
        let unit = self.cx.ty.unit;
        let (body, ty) = match view {
            Some(_) => {
                let checks = (elems.into_iter())
                    .map(|e| hir::Stmt {
                        span: e.span,
                        kind: hir::StmtKind::Expr(e),
                    })
                    .collect();
                let b = super::accessor_rmw::block(checks, None, span);
                (self.mk(H::Block(b), unit, span), unit)
            }
            None => (self.mk(H::Tuple(elems), target, span), target),
        };
        let arm = hir::Arm {
            pat: hir::Pat {
                kind: P::Tuple(pats),
                ty: h.ty,
                span,
            },
            guard: None,
            body,
        };
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms: vec![arm],
        };
        let checked = self.mk(kind, ty, span);
        let Some(v) = view else {
            return Ok(checked);
        };
        let check = hir::Stmt {
            span,
            kind: hir::StmtKind::Expr(checked),
        };
        let b = super::accessor_rmw::block(vec![check], Some(v), span);
        Ok(self.mk(H::Block(b), target, span))
    }

    /// One element of a [`tuple_assertion`](Self::tuple_assertion) as `t`.
    fn element_assertion(
        &mut self,
        v: hir::Expr,
        t: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if v.ty == t {
            return Ok(v);
        }
        if self.cx.dynamic(v.ty).is_some() {
            return self.coerce_dynamic(v, t, true);
        }
        self.try_coerce(v, t)
            .or_else(|h| self.param_as_object(h, t))
            .or_else(|h| self.narrowing_assertion(h, t, span))
            .or_else(|h| self.generic_assertion(h, t))
            .or_else(|h| self.generic_fixed_assertion(h, t))
    }

    /// Value `v` of the object literal at `lit` as its field's type `t`: converted, or, in a
    /// literal asserted to an object type (`{ id } as Product`), asserted as a tuple's element
    /// is; `coerce` reports a value that is neither.
    pub(super) fn literal_field(&mut self, v: hir::Expr, t: TyId, lit: Span) -> hir::Expr {
        if self.asserted_lit != Some(lit) {
            return self.coerce(v, t);
        }
        let span = v.span;
        match self.element_assertion(v, t, span) {
            Ok(h) => h,
            Err(h) => self.coerce(h, t),
        }
    }
}
