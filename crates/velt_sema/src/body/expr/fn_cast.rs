//! A function cast to one that takes `unknown` where it takes another type (`p as
//! Policy<unknown>` with `type Policy<P> = (p: P | null) => boolean`), as TypeScript allows: one
//! function type is comparable to the other. The function is wrapped in an arrow of the target's
//! type (`fn_widen.rs`), which converts each argument as `x as P` of an `unknown` does: checked at
//! run time, a `TypeError` for one that is no `P`, where Node passes it on.
//!
//! So is a member of a union cast to another union (`Policy<P> | Policy<P>[]` as `Policy<unknown> |
//! readonly Policy<unknown>[]`), and each function of an array cast to a read-only one, which is a
//! new array (one that can be written is a view of the array instead, `array_view_cast`). And an
//! object with such functions in its fields is a new object with them wrapped, under the rules of
//! any object converted by copying its fields (`crate::object_copies`).

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Nothing, PatKind as P, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `h as target` of a function, an array of them or a union with one (module docs); `Err(h)` for
    /// another cast.
    pub(super) fn fn_cast(&mut self, h: hir::Expr, target: TyId) -> Result<hir::Expr, hir::Expr> {
        if self.frameless() || !self.casts_fn(h.ty, target, true) {
            return Err(h);
        }
        let core = self.cx.ty.core(target).unwrap_or(target);
        if self.cx.ty.opt_payload(h.ty).is_some() {
            return self.fn_cast_present(h, target);
        }
        if self.cx.union_def(h.ty).is_some() {
            return self.map_members(h, target, &mut |s, v| {
                let v = match s.try_coerce(v, target) {
                    Ok(v) => return Some(v),
                    Err(v) => v,
                };
                let to = s.fn_cast_member(v.ty, core)?;
                let v = s.fn_cast(v, to).ok()?;
                s.try_coerce(v, target).ok()
            });
        }
        let to = match self.cx.union_def(core) {
            Some(_) => match self.fn_cast_member(h.ty, core) {
                Some(t) => t,
                None => return Err(h),
            },
            None => core,
        };
        let v = match self.cx.ty.kind(h.ty) {
            TyKind::Array(_) => self.fn_array_cast(h, to)?,
            TyKind::Adt(..) => self.as_cast(|s| s.try_coerce(h, to))?,
            _ => self.one_fn_cast(h, to)?,
        };
        self.try_coerce(v, target)
    }

    /// [`Self::fn_cast`] of an `h` that may be `null` or `undefined`, which stays that.
    fn fn_cast_present(&mut self, h: hir::Expr, target: TyId) -> Result<hir::Expr, hir::Expr> {
        let Some(payload) = self.cx.ty.opt_payload(h.ty) else {
            return Err(h);
        };
        let (keep, span) = (h.clone(), h.span);
        let (l, mode) = self.option_binding(&h, payload, "<cast>", false);
        let v = self.mk(H::Local(l, mode), payload, span);
        let Ok(there) = self.fn_cast(v, target) else {
            return Err(keep);
        };
        let bound = self.pat(P::Binding(l, mode), payload, span);
        let arm = |pat, body| hir::Arm {
            pat,
            guard: None,
            body,
        };
        let missing = self.mk(H::Lit(hir::Lit::Null), target, span);
        let arms = vec![
            arm(self.present_pat(bound, h.ty, span), there),
            arm(self.pat(P::Wildcard, h.ty, span), missing),
        ];
        let scrutinee = Box::new(h);
        Ok(self.mk(H::Match { scrutinee, arms }, target, span))
    }

    /// The member of the union `u` that a function or an array of them, a `t`, is cast to.
    fn fn_cast_member(&mut self, t: TyId, u: TyId) -> Option<TyId> {
        let members = self.cx.union_members(u)?;
        members.into_iter().find(|m| self.casts_fn(t, *m, true))
    }

    /// Is a cast of a `t` to `target` one of these (module docs)? `objects`: also of an object with
    /// functions, but not in another's field.
    pub(super) fn casts_fn(&mut self, t: TyId, target: TyId, objects: bool) -> bool {
        // A `null` or an `undefined` stays the one it is.
        if let Some(from) = self.cx.ty.nothing_of(t) {
            let to = self.cx.ty.nothing_of(target);
            if to != Some(from) || from == Nothing::Both {
                return false;
            }
        }
        let t = self.cx.ty.core(t).unwrap_or(t);
        let target = self.cx.ty.core(target).unwrap_or(target);
        if let Some(members) = self.cx.union_members(target) {
            // One of a union's: each member that is no function converts as it is.
            let from = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
            return (from.into_iter())
                .any(|f| members.iter().any(|m| self.casts_fn(f, *m, objects)));
        }
        if let (Some(a), Some(b)) = (self.cx.ty.array_elem(t), self.readonly_elem(target)) {
            return self.casts_fn(a, b, false);
        }
        if objects && self.cx.is_object_type(t) && self.cx.is_object_type(target) {
            return self.casts_fields(t, target);
        }
        let (a, b) = (self.cx.ty.kind(t).clone(), self.cx.ty.kind(target).clone());
        let (
            TyKind::FnPtr {
                params: own,
                ret,
                rest: false,
                ..
            },
            TyKind::FnPtr {
                params: given,
                ret: want,
                rest: false,
                ..
            },
        ) = (a, b)
        else {
            return false;
        };
        let mut unknown = false;
        let params = own.len() <= given.len()
            && own.iter().zip(&given).all(|(&p, &g)| {
                let dynamic = self.is_dynamic_or_missing(g) && !self.is_dynamic_or_missing(p);
                unknown |= dynamic;
                dynamic || self.cx.same_ty(g, p) || self.converts_to(g, p)
            });
        let boxed = self.is_dynamic_or_missing(want) && !self.is_dynamic_or_missing(ret);
        params
            && (unknown || boxed)
            && (boxed || self.cx.same_ty(ret, want) || self.converts_to(ret, want))
    }

    /// Is an object of the type `t` cast to `target` one with functions cast in its fields?
    fn casts_fields(&mut self, t: TyId, target: TyId) -> bool {
        let names = self.field_names(target).unwrap_or_default();
        let mut one = false;
        for n in &names {
            let (Some((_, a)), Some((_, b))) = (self.field_of(t, n), self.field_of(target, n))
            else {
                return false;
            };
            let cast = self.casts_fn(a, b, false);
            one |= cast;
            if !cast && !self.cx.same_ty(a, b) && !self.converts_to(a, b) {
                return false;
            }
        }
        one
    }

    /// Is `t` an `unknown` or an `any`, or one that may be `null`?
    fn is_dynamic_or_missing(&self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.cx.dynamic(core).is_some()
    }

    /// The element type of a read-only array.
    fn readonly_elem(&self, t: TyId) -> Option<TyId> {
        self.cx.ty.readonly_elem(t).copied()
    }

    /// `f`, where an `unknown` converts as a cast of it does.
    fn as_cast<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let was = (self.adapting, self.casting);
        (self.adapting, self.casting) = (true, true);
        let v = f(self);
        (self.adapting, self.casting) = was;
        v
    }

    fn one_fn_cast(&mut self, h: hir::Expr, to: TyId) -> Result<hir::Expr, hir::Expr> {
        let (h, lets) = self.kept_fn(h);
        let w = self.as_cast(|s| s.wrapped_as(h, to));
        w.map(|w| self.with_lets(lets, w))
    }

    fn fn_array_cast(&mut self, h: hir::Expr, to: TyId) -> Result<hir::Expr, hir::Expr> {
        let Some(elem) = self.readonly_elem(to) else {
            return Err(h);
        };
        let written = self.cx.ty.array(elem);
        let (h, lets) = self.kept_fn(h);
        let w = self.as_cast(|s| s.mapped_array(h, written));
        let w = w.map(|w| self.with_lets(lets, w))?;
        self.try_coerce(w, to)
    }

    /// A share of `h` in a variable of its own, where it is one or a part of one, and that
    /// variable: a parameter and what a union holds are only borrowed.
    fn kept_fn(&mut self, h: hir::Expr) -> (hir::Expr, Vec<hir::Stmt>) {
        let mut lets = vec![];
        if !crate::body::places::is_place(&h) {
            return (h, lets);
        }
        let h = self.share_if_place(h);
        let h = self.temp("<cast fn>", h, &mut lets);
        (h, lets)
    }
}
