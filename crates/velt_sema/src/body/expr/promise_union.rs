//! `Promise.resolve(x)` where `x` is a union with promise members (`R | Promise<R>`, the result
//! of a sync-or-async callback): as in JS a promise member is the result itself and any other
//! value is resolved into one. Lowered as a `match` on `x` whose arms all give the one
//! `Promise<T, E>`: `T` from the type argument or the expected type, else the union of the
//! promises' payloads and the other members (as for `await`, `await_union.rs`). An optional
//! such union (`A | Promise<A>` where `A` holds `null`), or an optional promise, resolves its
//! nothing as a value.

use velt_common::{Diagnostic, Span};

use super::super::LocalKind;
use crate::body::FnCx;
use crate::ctx::Item;
use crate::hir::{self, ExprKind as H, PatKind as P, TyId, UseMode};

impl FnCx<'_, '_> {
    /// The promise `Promise.resolve(h)` gives when `h` is a union with a promise member, with
    /// `value` the `T` asked for; `Err(h)` otherwise.
    pub(super) fn resolve_promise_union(
        &mut self,
        h: hir::Expr,
        value: Option<TyId>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // `A | Promise<A>` with `A` holding `null`, `undefined` or both: an option of the union.
        if let Some(inner) = self.present_payload(h.ty) {
            return self.resolve_optional_union(h, inner, value, span);
        }
        let Some(members) = self.promise_members(h.ty) else {
            return Err(h);
        };
        let Some(Item::Def(d)) = self.cx.prelude.get("promiseResolve").cloned() else {
            return Err(h);
        };
        let Some((t, e)) = self.resolved_types(&members, value, None, span) else {
            return Err(h);
        };
        let target = self.cx.ty.promise_rejecting(t, e);
        let mut failed = None;
        let r = self.map_members_in(h, target, None, &mut |s, v| {
            failed = Some(v.ty);
            // The promise itself, its value read as a `t` (`promiseConvert`, no microtask more).
            if s.cx.ty.promise_payload(v.ty).is_some() {
                return s.settling_as(v, target).ok();
            }
            let v = s.try_coerce(v, t).ok()?;
            let mut report = |s: &mut Self, _: &str, expected: TyId, found: &hir::Expr| {
                s.report_mismatch(expected, found);
            };
            let call = s.call_checked(d, vec![v], span, &mut report);
            s.try_coerce(call, target).ok()
        });
        // Once the union has a promise member, the old path would resolve to the promise itself.
        Ok(match r {
            Ok(p) => p,
            Err(_) => {
                let m = failed.unwrap_or(t);
                self.unsupported_resolve(m, t, span)
            }
        })
    }

    /// The members of the union `ty` when one of them is a promise.
    fn promise_members(&mut self, ty: TyId) -> Option<Vec<TyId>> {
        let members = self
            .cx
            .union_def(ty)
            .and_then(|_| self.cx.union_members(ty))?;
        members
            .iter()
            .any(|m| self.cx.ty.promise_payload(*m).is_some())
            .then_some(members)
    }

    /// The `T` and `E` of the `Promise<T, E>` that resolving a value of the union `members`
    /// (and `nothing`) gives: `T` is `value` when asked for, else the payloads and the other
    /// members; `None` for an error type.
    fn resolved_types(
        &mut self,
        members: &[TyId],
        value: Option<TyId>,
        nothing: Option<hir::Nothing>,
        span: Span,
    ) -> Option<(TyId, TyId)> {
        let never = self.cx.ty.never;
        let (mut values, mut errors) = (vec![], vec![]);
        for m in members {
            let v = self.cx.ty.promise_payload(*m).unwrap_or(*m);
            if v != never && !values.contains(&v) {
                values.push(v);
            }
            match self.cx.ty.promise_error(*m) {
                Some(e) if e != never && !errors.contains(&e) => errors.push(e),
                _ => {}
            }
        }
        let unit = self.cx.ty.unit;
        let t = match value {
            Some(t) => t,
            // `Promise<void> | undefined`: `void`, as `await` gives (`awaited_members`), and
            // `Promise<void> | null` a `null | undefined`.
            None if !values.is_empty() && values.iter().all(|v| *v == unit) => {
                nothing.map_or(unit, |n| self.type_or_nothing(unit, n))
            }
            None if values.len() <= 1 && nothing.is_none() => {
                values.first().copied().unwrap_or(never)
            }
            None => self.cx.union_with(&values, nothing, span),
        };
        let e = match errors.as_slice() {
            [] => never,
            [e] => *e,
            _ => self.cx.union_of(&errors, false, span),
        };
        let error = self.cx.ty.error;
        (t != error && e != error).then_some((t, e))
    }

    /// `Promise.resolve(h)` of an optional union with a promise member (`A | Promise<A>` where
    /// `A` holds `null`, `undefined` or both): `match (h) { Some(u) => Promise.resolve(u),
    /// null => Promise.resolve(null), undefined => Promise.resolve(undefined) }`, each a
    /// `Promise<T, E>` with `T` holding the nothings, which stay apart as in Node.
    fn resolve_optional_union(
        &mut self,
        h: hir::Expr,
        inner: TyId,
        value: Option<TyId>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // `Promise<T> | undefined`: one member, no union.
        let one = self.cx.ty.promise_payload(inner).is_some();
        let members = match one {
            true => Some(vec![inner]),
            false => self.promise_members(inner),
        };
        let Some(members) = members else {
            return Err(h);
        };
        let Some(Item::Def(d)) = self.cx.prelude.get("promiseResolve").cloned() else {
            return Err(h);
        };
        let sty = h.ty;
        let Some(nothing) = self.cx.ty.nothing_of(sty) else {
            return Err(h);
        };
        let Some((t, e)) = self.resolved_types(&members, value, Some(nothing), span) else {
            return Err(h);
        };
        // The nothings must have their place in the `T` asked for: else the plain path reports.
        let fits = self
            .cx
            .ty
            .nothing_of(t)
            .is_some_and(|n| n.join(nothing) == n)
            || self.cx.dynamic(t).is_some()
            || t == self.cx.ty.unit;
        if !fits {
            return Err(h);
        }
        let target = self.cx.ty.promise_rejecting(t, e);
        let mode = if self.cx.is_copy(inner) {
            UseMode::Copy
        } else {
            UseMode::Move
        };
        let b = self.new_local("<resolved>", inner, false, span, LocalKind::Bind);
        let bind = self.pat(P::Binding(b, mode), inner, span);
        let read = self.mk(H::Local(b, mode), inner, span);
        // A promise is the result itself, its value read as one that may be missing.
        let some = match one {
            true => self.settling_as(read, target),
            false => self.resolve_promise_union(read, Some(t), span),
        };
        let some = match some {
            Ok(p) => p,
            Err(_) => return Ok(self.unsupported_resolve(inner, t, span)),
        };
        let mut arms = vec![hir::Arm {
            pat: self.present_pat(bind, sty, span),
            guard: None,
            body: some,
        }];
        let which = match nothing {
            hir::Nothing::Both => vec![hir::Nothing::Null, hir::Nothing::Undefined],
            n => vec![n],
        };
        for n in which {
            let void = t == self.cx.ty.unit;
            let args = match self.cx.dynamic(t) {
                _ if void => vec![],
                Some(_) => vec![self.dynamic_nothing(n, t, span)],
                None => vec![self.nothing_value(n, t, span)],
            };
            let d = match self.cx.prelude.get("promiseResolveVoid") {
                Some(Item::Def(v)) if void => *v,
                _ => d,
            };
            let mut report = |s: &mut Self, _: &str, expected: TyId, found: &hir::Expr| {
                s.report_mismatch(expected, found);
            };
            let call = self.call_checked(d, args, span, &mut report);
            let body = match self.try_coerce(call, target) {
                Ok(c) => c,
                Err(_) => return Ok(self.unsupported_resolve(sty, t, span)),
            };
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, sty, span),
                guard: None,
                body,
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, target, span))
    }

    /// The promise `p` as a `target` holding its values: a `Promise<void>` settles with
    /// `undefined` where the target's value may be that.
    fn settling_as(&mut self, p: hir::Expr, target: TyId) -> Result<hir::Expr, hir::Expr> {
        let unit = self.cx.ty.unit;
        let value = (self.cx.ty.promise_payload(target)).filter(|v| *v != unit);
        let undefined = value.filter(|v| {
            (self.cx.ty.nothing_of(*v)).is_some_and(|n| n.has_undefined())
                && self.cx.ty.promise_payload(p.ty) == Some(unit)
        });
        match undefined {
            Some(v) => Ok(self.promise_then(p, target, v, false)),
            None => self.try_coerce(p, target),
        }
    }

    fn unsupported_resolve(&mut self, m: TyId, t: TyId, span: Span) -> hir::Expr {
        let (mn, tn) = (self.cx.display(m), self.cx.display(t));
        self.cx.error(Diagnostic::error(
            format!("`Promise.resolve` of a `{mn}` as a `Promise<{tn}>` is not supported yet"),
            span,
        ));
        self.error_expr(span)
    }
}
