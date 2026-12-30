//! Coercions of generic values and instances (#1212, #1185): a type parameter bounded by an
//! array type as that array, and a promise as a promise of `unknown`, `any` or `void`.

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is `h` a value of a type parameter bounded by an array type whose elements `exp`'s are
    /// (`array_bound_value`)?
    pub(super) fn array_bound_target(&mut self, h: &hir::Expr, exp: TyId) -> bool {
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return false;
        };
        let elem = |cx: &crate::ctx::Ctx, t: TyId| match cx.ty.kind(t) {
            TyKind::Array(e) => Some(*e),
            _ => None,
        };
        let want = elem(self.cx, exp);
        want.is_some()
            && self
                .cx
                .constraint_of(p)
                .is_some_and(|b| elem(self.cx, b) == want)
    }

    /// `Promise<A, E>` where `Promise<B, E>` is expected and `B` is `unknown` / `any`, a type every
    /// value of `A` converts to (`Promise<number>` as `Promise<number | string>`, #4011;
    /// `Promise<Dog>` as `Promise<Animal>` or of an interface `Dog` implements, #5885), or
    /// `void` for an `A` that is `undefined` (TypeScript relates them; issue #1185):
    /// the same promise with the value as a `B` (`Intrinsic::PromiseWiden`) where it converts as it
    /// is stored (`covariant::settles_as`), else `p.then((v): B => v)` (or `p.then(() => {})` for
    /// `void`), a promise settling with the same value as `B` once `p` does, and rejecting as `p`
    /// does. That one settles a step later than `p` when it has several handlers (#6158).
    pub(super) fn promise_retype(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let (&TyKind::Promise(a, e), &TyKind::Promise(b, f)) =
            (self.cx.ty.kind(h.ty), self.cx.ty.kind(exp))
        else {
            return Err(h);
        };
        let dynamic = matches!(
            self.cx.dynamic(b),
            Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
        );
        let to_void = b == self.cx.ty.unit && a == self.cx.ty.undefined();
        let converts = !dynamic && !to_void && a != b && !self.cx.ty.is_bottom(a);
        let converts = converts && (self.value_widens(a, b, 0) || self.converts_to(a, b));
        // The `then` call keeps the rejections; its result widens to `f` when `f` allows them.
        let widens = e == f || self.cx.error_outside(Some(f), Some(e)).is_none();
        if a == b || !widens || !(dynamic || to_void || converts) || self.cx.ty.is_bottom(a) {
            return Err(h);
        }
        // Stored as the wider type when it settles, which is when `h` does.
        if converts && crate::collect::covariant::settles_as(self.cx, a, b) {
            let span = h.span;
            let widen = hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
                args: vec![h],
            };
            return Ok(self.mk(widen, exp, span));
        }
        // The `then` call converts nothing of its own; guard against meeting this again.
        thread_local!(static IN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
        if IN.with(|c| c.replace(true)) {
            return Err(h);
        }
        let r = self.promise_then(h, exp, b, to_void);
        IN.with(|c| c.set(false));
        Ok(r)
    }

    /// [`Self::promise_retype`]'s `h.then(…)`; a `Promise<void>` settles with `undefined`.
    pub(super) fn promise_then(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        b: TyId,
        to_void: bool,
    ) -> hir::Expr {
        let span = h.span;
        let syn = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span,
        };
        let v = ast::Ident {
            name: "<v>".into(),
            span,
        };
        let from_void = self.cx.ty.promise_payload(h.ty) == Some(self.cx.ty.unit);
        let (params, body) = match to_void {
            _ if from_void => (
                vec![],
                ast::ArrowBody::Expr(Box::new(syn(ast::ExprKind::Lit(ast::Lit::Undefined)))),
            ),
            true => (
                vec![],
                ast::ArrowBody::Block(Box::new(ast::Block {
                    stmts: vec![],
                    span,
                })),
            ),
            false => (
                vec![ast::ArrowParam {
                    name: v.clone(),
                    pattern: None,
                    ty: None,
                    default: None,
                    optional: false,
                    rest: false,
                }],
                ast::ArrowBody::Expr(Box::new(syn(ast::ExprKind::Ident(v)))),
            ),
        };
        // The callback's result is a `B` (`(v): unknown => v`), and so is the promise's value.
        // A union is named for the callback alone (`TyEnv::locals`).
        let b_name = match self.cx.dynamic(b) {
            Some(crate::any::Dynamic::Any) => "any",
            Some(crate::any::Dynamic::Unknown) => "unknown",
            None if to_void => "void",
            _ => VALUE_NAME,
        };
        let b_ty = ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ast::Ident {
                    name: b_name.into(),
                    span,
                }],
                args: vec![],
            },
            span,
        };
        let arrow = syn(ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: params.into(),
            ret: Some(Box::new(b_ty)),
            throws: None,
            body,
            is_async: false,
        });
        let named = b_name == VALUE_NAME;
        if named {
            self.env.locals.push((VALUE_NAME.into(), b));
        }
        let r = self.with_temp("<promise>", h, span, span, |s, p| {
            let then = syn(ast::ExprKind::Member {
                object: Box::new(p.clone()),
                prop: ast::Ident {
                    name: super::promise_then::CONVERT_THEN.into(),
                    span,
                },
                optional: false,
            });
            let call = syn(ast::ExprKind::Call {
                callee: Box::new(then),
                type_args: vec![],
                args: vec![arrow],
                optional: false,
            });
            let r = s.expr(&call, None, crate::body::Want::Move);
            // It is the same promise in JS (#1682).
            let r = match s.cx.ty.has_error(r.ty) {
                true => r,
                false => {
                    let held = s.expr(p, None, crate::body::Want::Move);
                    let (ty, args) = (r.ty, vec![r, held]);
                    let callee = hir::Callee::Intrinsic(hir::Intrinsic::PromiseSame);
                    s.mk(hir::ExprKind::Call { callee, args }, ty, span)
                }
            };
            match r.ty == exp || s.cx.ty.has_error(r.ty) {
                true => r,
                false => s.coerce(r, exp),
            }
        });
        if named {
            self.env.locals.pop();
        }
        r
    }

    /// The target of `p as Promise<B>` for a promise `p` that rejects with `E`: `Promise<B, E>`.
    /// TypeScript's promise has no error type, so `Promise<B>` written in a cast keeps `p`'s, as
    /// an annotation does (`const q: Promise<B> = p`), and so does a generator type; any other
    /// target as it is.
    pub(super) fn cast_keeps_rejections(&mut self, inner: &hir::Expr, target: TyId) -> TyId {
        // A union holding one promise type (`xs[0] as Promise<never>` for
        // `xs = [Promise.reject(e), 1]`, a `f64 | Promise<never, Error>`): that member, its
        // rejections kept, so the cast narrows to it (#4374). With promise members of other
        // value types the cast stays refused, rather than stopping at run time on another member.
        if let (Some(members), &TyKind::Promise(b, f)) =
            (self.cx.union_members(inner.ty), self.cx.ty.kind(target))
        {
            let promises: Vec<TyId> = (members.iter().copied())
                .filter(|&m| matches!(self.cx.ty.kind(m), TyKind::Promise(..)))
                .collect();
            if let (true, [only]) = (
                f == self.cx.ty.never && !members.contains(&target),
                &*promises,
            ) {
                if let TyKind::Promise(v, e) = *self.cx.ty.kind(*only) {
                    if v == b && !self.cx.ty.is_bottom(e) {
                        return *only;
                    }
                }
            }
        }
        match (self.cx.ty.kind(inner.ty), self.cx.ty.kind(target)) {
            (&TyKind::Promise(_, e), &TyKind::Promise(b, f))
                if f == self.cx.ty.never && !self.cx.ty.is_bottom(e) =>
            {
                self.cx.ty.promise_rejecting(b, e)
            }
            // A generator's error type is written nowhere either: `(a as Generator<T>) as
            // Generator<T>` throws what the first does.
            (TyKind::Adt(d, from), TyKind::Adt(c, to))
                if d == c
                    && self.cx.is_generator_class(*d)
                    && to.get(1) == Some(&self.cx.ty.never)
                    && from.get(1).is_some_and(|&e| !self.cx.ty.is_bottom(e)) =>
            {
                let (d, mut args) = (*d, to.clone());
                args[1] = from[1];
                self.cx.ty.intern(TyKind::Adt(d, args))
            }
            // Nor is an iterable's (`items() as AsyncIterable<T>`).
            (_, TyKind::Dyn(i, to))
                if self.cx.is_iteration(*i) && to.get(1) == Some(&self.cx.ty.never) =>
            {
                let e = match self.cx.ty.kind(inner.ty).clone() {
                    TyKind::Dyn(d, from) if d == *i => from.get(1).copied(),
                    _ => (self.cx.find_impl(inner.ty, *i)).and_then(|(_, a, _)| a.get(1).copied()),
                };
                match e.filter(|&e| !self.cx.ty.is_bottom(e) && !self.cx.ty.has_error(e)) {
                    Some(e) => self.cx.with_generator_error(target, e),
                    None => target,
                }
            }
            _ => target,
        }
    }

    /// Does every value of `a` belong to `b`, a union or a nullable type (`number` of `number |
    /// string`, `string | null` of `string | number | null | undefined`)?
    fn value_widens(&mut self, a: TyId, b: TyId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth > 4 {
            return false;
        }
        if let TyKind::Option(bp, m) = *self.cx.ty.kind(b) {
            if let TyKind::Option(ap, n) = *self.cx.ty.kind(a) {
                // `null` alone is a nullable `never` (`Promise<null>`).
                let none = ap == self.cx.ty.never;
                return n.join(m) == m && (none || self.value_widens(ap, bp, depth + 1));
            }
            let (undefined, null) = (self.cx.ty.undefined(), self.cx.ty.null_alone());
            return (a == undefined && m != Nothing::Null)
                || (a == null && m != Nothing::Undefined)
                || self.value_widens(a, bp, depth + 1);
        }
        let Some(bs) = self.cx.union_members(b) else {
            return false;
        };
        match self.cx.union_members(a) {
            Some(xs) => xs.iter().all(|x| bs.contains(x)),
            None => bs.contains(&a),
        }
    }
}

/// The name [`FnCx::promise_then`]'s callback gives its result type `B` when `B` is a union.
const VALUE_NAME: &str = "<promise value>";
