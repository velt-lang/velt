//! `p.then(f)`, `p.then(f, g)`, `p.catch(g)` and `p.finally(h)` on a promise: calls of the
//! prelude's `promiseThen` family (std/prelude/promise.velt, `catch`'s in promise_catch.velt),
//! which take the promise. A callback that returns a promise selects the `…Async` form, which awaits it (flattening, as in JS).

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::hir::{self, PassMode, TyId, TyKind};

/// The method of a compiler-made conversion of a promise's value (`<promise>.<convert then>(f)`, a
/// name with a space, which no identifier the lexer reads can be): a `then` that settles when its
/// promise does (`promiseConvert`), since in JS the converted promise is the same promise (#3277).
pub(super) const CONVERT_THEN: &str = "<convert then>";

/// Is `name` a method a promise has (`then`, `catch`, `finally`), or [`CONVERT_THEN`]?
pub(crate) fn is_promise_callback_method(name: &str) -> bool {
    matches!(name, "then" | "catch" | "finally" | CONVERT_THEN)
}

/// Is `name` one of the prelude functions these methods compile to?
pub(crate) fn is_promise_callback_fn(name: &str) -> bool {
    matches!(
        name,
        "promiseThen"
            | "promiseThenThrows"
            | "promiseThenAsync"
            | "promiseThenAsyncThrows"
            | "promiseThenElse"
            | "promiseThenElseAsync"
            | "promiseCatch"
            | "promiseCatchAsync"
            | "promiseCatchNever"
            | "promiseCatchNeverAsync"
            | "promiseCatchVoid"
            | "promiseCatchVoidAsync"
            | "promiseCatchOtherAsync"
            | "promiseVoidCatch"
            | "promiseVoidCatchAsync"
            | "promiseFinally"
            | "promiseFinallyThrows"
            | "promiseFinallyAsync"
            | "promiseFinallyAsyncThrows"
    )
}

impl FnCx<'_, '_> {
    /// What a callback of type `t` gives (its promise's value when it returns one) and what it
    /// throws (its promise's error type too; `None`: nothing).
    fn callback_parts(&mut self, t: TyId) -> (TyId, Option<TyId>) {
        let TyKind::FnPtr { ret, throws, .. } = *self.cx.ty.kind(t) else {
            return (t, None);
        };
        match *self.cx.ty.kind(ret) {
            TyKind::Promise(v, e) => (v, self.cx.error_union(&[e, throws])),
            _ => (ret, self.cx.error_union(&[throws])),
        }
    }

    /// `then(f, g)`: what the new promise gives and rejects with. Callbacks that give different
    /// types or throw different errors are converted to one function type giving their union
    /// and throwing both callbacks' errors, as TypeScript types the call
    /// (`Promise<TResult1 | TResult2>`); a callback that never returns (`(e) => { throw e; }`)
    /// adds nothing to the value type. `None` after reporting a callback that doesn't convert.
    fn then_else_types(
        &mut self,
        callbacks: &mut [(hir::Expr, bool)],
        (u, xf): (TyId, Option<TyId>),
        (ug, xg): (TyId, Option<TyId>),
        all_async: bool,
        span: Span,
    ) -> Option<(TyId, TyId)> {
        let never = self.cx.ty.never;
        if all_async && u != ug {
            // Not yet: the callbacks' promises would convert to a promise of the union.
            let (a, b) = (
                self.cx.display(callbacks[0].0.ty),
                self.cx.display(callbacks[1].0.ty),
            );
            self.cx.err(
                format!("the async callbacks of `then(onFulfilled, onRejected)` must give the same type; found `{a}` and `{b}`"),
                span,
            );
            return None;
        }
        let v = if u == ug || self.cx.ty.is_bottom(ug) {
            u
        } else if self.cx.ty.is_bottom(u) {
            ug
        } else {
            let (wu, wg) = (self.cx.widened(u), self.cx.widened(ug));
            self.cx.union_of(&[wu, wg], false, span)
        };
        let errs: Vec<TyId> = [xf, xg].into_iter().flatten().collect();
        let f = self.cx.error_union(&errs).unwrap_or(never);
        let unit = self.cx.ty.unit;
        for (h, _) in callbacks.iter_mut() {
            let TyKind::FnPtr {
                params,
                rest,
                ret: own,
                ..
            } = self.cx.ty.kind(h.ty).clone()
            else {
                continue;
            };
            // A callback returning nothing gives `undefined` in the union (`T | void`).
            let undefined = !all_async && own == unit && v != unit;
            let (ret, throws) = match all_async {
                true => (self.cx.ty.promise_rejecting(v, f), never),
                false => (v, f),
            };
            let exp = self.cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            });
            if exp == h.ty {
                continue;
            }
            let placeholder = self.error_expr(h.span);
            let taken = std::mem::replace(h, placeholder);
            let converted = match undefined {
                true => self.adapt_fn_as(taken, exp, true),
                false => self
                    .try_coerce(taken, exp)
                    .or_else(|w| self.adapt_fn(w, exp)),
            };
            match converted {
                Ok(w) => *h = w,
                Err(w) => {
                    self.report_mismatch(exp, &w);
                    return None;
                }
            }
        }
        Some((v, f))
    }

    /// The one callback of `then(f)` / `finally(h)` converted to throw (or, async, reject with)
    /// `j`, the union of its errors and the promise's. False after reporting a callback that
    /// doesn't convert.
    fn callback_throws_as(
        &mut self,
        callbacks: &mut [(hir::Expr, bool)],
        j: TyId,
        all_async: bool,
    ) -> bool {
        let Some((h, _)) = callbacks.first_mut() else {
            return true;
        };
        let TyKind::FnPtr {
            params, rest, ret, ..
        } = self.cx.ty.kind(h.ty).clone()
        else {
            return true;
        };
        let never = self.cx.ty.never;
        let (ret, throws) = match (all_async, self.cx.ty.kind(ret)) {
            (true, &TyKind::Promise(v, _)) => (self.cx.ty.promise_rejecting(v, j), never),
            _ => (ret, j),
        };
        let exp = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        if exp == h.ty {
            return true;
        }
        let placeholder = self.error_expr(h.span);
        let taken = std::mem::replace(h, placeholder);
        match self
            .try_coerce(taken, exp)
            .or_else(|w| self.adapt_fn(w, exp))
        {
            Ok(w) => {
                *h = w;
                true
            }
            Err(w) => {
                self.report_mismatch(exp, &w);
                false
            }
        }
    }

    /// The one callback of `catch` converted to give `v` and throw `g` (async: to give a
    /// `Promise<v, g>`), a literal's type widened (`async () => "s"` as a `Promise<string>`).
    /// False after reporting a callback that doesn't convert.
    fn callback_gives(
        &mut self,
        callbacks: &mut [(hir::Expr, bool)],
        v: TyId,
        g: TyId,
        all_async: bool,
    ) -> bool {
        let Some((h, _)) = callbacks.first_mut() else {
            return true;
        };
        let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(h.ty).clone() else {
            return true;
        };
        let never = self.cx.ty.never;
        let (ret, throws) = match all_async {
            true => (self.cx.ty.promise_rejecting(v, g), never),
            false => (v, g),
        };
        let exp = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        if exp == h.ty {
            return true;
        }
        let placeholder = self.error_expr(h.span);
        let taken = std::mem::replace(h, placeholder);
        match (self.try_coerce(taken, exp)).or_else(|w| self.adapt_fn(w, exp)) {
            Ok(w) => {
                *h = w;
                true
            }
            Err(w) => {
                self.report_mismatch(exp, &w);
                false
            }
        }
    }

    /// The callback `h` as a function taking `params` (what the promise passes it): one whose
    /// parameters are wider (`(v: any) => …` for a `Promise<number>`) is wrapped so each
    /// argument converts (`fn_widen`), and so is one taking fewer, as it is called with all of
    /// them. `None` after reporting a parameter the value doesn't convert to, or more parameters
    /// than are passed.
    fn callback_takes(&mut self, h: hir::Expr, params: &[TyId]) -> Option<hir::Expr> {
        let TyKind::FnPtr {
            params: own,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(h.ty).clone()
        else {
            return Some(h);
        };
        // More parameters that must be passed, or a rest parameter, are a mismatch (no argument
        // would be there), as for any callback.
        if !rest && own == params {
            return Some(h);
        }
        let exp = self.cx.ty.intern(TyKind::FnPtr {
            params: params.to_vec(),
            ret,
            throws,
            rest,
        });
        match self.try_coerce(h, exp) {
            Ok(h) => Some(h),
            Err(h) => {
                self.report_mismatch(exp, &h);
                None
            }
        }
    }

    /// `(v) => v` for a promise of `t`, giving `v` (the join of `t` and the handler's type): the
    /// fulfilled callback of a `catch` whose handler gives another type, which runs as `then`
    /// with both callbacks (#4374). Typed as giving the join, it converts the value itself, as
    /// `then((x): T | U => x, handler)` does, rather than through an adapter.
    fn passing_callback(&mut self, t: TyId, v: TyId, span: Span) -> hir::Expr {
        let name = ast::Ident {
            name: "#fulfilled".into(),
            span,
        };
        let param = ast::ArrowParam {
            name: name.clone(),
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        };
        let body = super::setters::synth(ast::ExprKind::Ident(name), span);
        let arrow = super::setters::synth(
            ast::ExprKind::Arrow {
                type_params: vec![],
                params: vec![param],
                ret: None,
                throws: None,
                body: ast::ArrowBody::Expr(Box::new(body)),
                is_async: false,
            },
            span,
        );
        let never = self.cx.ty.never;
        let exp = self.cx.ty.intern(TyKind::FnPtr {
            params: vec![t],
            ret: v,
            throws: never,
            rest: false,
        });
        self.closure(&arrow, Some(exp), false)
    }

    /// Is `h` a `p.then(…)` / `catch` / `finally` call? Its promise may be dropped (`p.then(f);`
    /// as a statement): like JS, it runs to completion, and a rejection nobody handles is
    /// reported as uncaught.
    pub(crate) fn is_promise_callback_call(&self, e: &ast::Expr, h: &hir::Expr) -> bool {
        let ast::ExprKind::Call { callee, .. } = &e.kind else {
            return false;
        };
        let ast::ExprKind::Member { prop, .. } = &callee.kind else {
            return false;
        };
        is_promise_callback_method(&prop.name) && self.calls_promise_callback_fn(h)
    }

    /// Is `h` a call of one of the prelude's `promiseThen` functions (std/prelude/promise.velt,
    /// promise_catch.velt)?
    fn calls_promise_callback_fn(&self, h: &hir::Expr) -> bool {
        if let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, _),
            ..
        } = &h.kind
        {
            let info = self.cx.fn_info(*d);
            return self.cx.scopes[info.module].is_std
                && info
                    .name
                    .rsplit("::")
                    .next()
                    .is_some_and(is_promise_callback_fn);
        }
        false
    }

    /// A call of the promise method `name` with `n` arguments: does a handler of the program's own
    /// take what the promise rejects with (`FnSites::takes_errors`)?
    pub(super) fn note_rejection_taken(&mut self, name: &str, n: usize) {
        let taken = name == "catch" || (name == "then" && n == 2);
        self.cx.fn_sites.takes_errors |= taken && !self.cx.scopes[self.module].is_std;
    }

    /// `recv.<prop>(args)` where `recv` is a promise and `prop` a callback method.
    pub(crate) fn promise_callback_call(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let TyKind::Promise(t, e) = *self.cx.ty.kind(recv.ty) else {
            panic!("ICE: promise_callback_call on a non-promise receiver");
        };
        // `then(null, g)` / `then(undefined, g)` is `catch(g)`, and `then(f, null)` is `then(f)`,
        // as in JS (an absent callback passes the value or the reason through).
        let absent = |a: &ast::Expr| {
            matches!(
                a.kind,
                ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined)
            )
        };
        let convert = prop.name == CONVERT_THEN;
        let (method, args) = match (prop.name.as_str(), args) {
            (CONVERT_THEN, _) => ("then", args),
            ("then", [f, g]) if absent(f) && !absent(g) => ("catch", std::slice::from_ref(g)),
            ("then", [f, g]) if absent(g) && !absent(f) => ("then", std::slice::from_ref(f)),
            (m, _) => (m, args),
        };
        self.note_rejection_taken(method, args.len());
        let max = if method == "then" { 2 } else { 1 };
        if args.is_empty() || args.len() > max {
            self.arg_count_error(&format!("`{method}`"), 1, max, args.len(), span);
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        // The reason a callback gets, without the traps' error-set variables, assumed empty
        // (`assume_trap_vars_empty`): a conversion of the reason is made for the type it has
        // once they are solved. When one is not empty, the program is checked again with the
        // solved sets.
        let reason = self.cx.assume_trap_vars_empty(Some(e));
        let reason = reason.unwrap_or(self.cx.ty.never);
        let mut callbacks = vec![];
        for (i, a) in args.iter().enumerate() {
            // What the callback gets: the value (`then`'s first), the reason (`then`'s second,
            // `catch`), or nothing (`finally`).
            let params: Vec<TyId> = match (method, i) {
                ("then", 0) => vec![t],
                ("finally", _) => vec![],
                _ => vec![reason],
            };
            let error = self.cx.ty.error;
            // `p.catch(() => null)` (or `undefined`): the literal is of the promise's value type,
            // as TypeScript's `Promise<T | null>` infers it, where nothing else would type it.
            let ret = match (method, super::args::as_arrow(a)) {
                ("catch", Some(arrow))
                    if nothing_body(arrow).is_some() && self.cx.ty.opt_payload(t).is_some() =>
                {
                    t
                }
                // `() => null` where the value isn't nullable: a `T | null`, which joins with the
                // value (TypeScript's `Promise<T | null>`); `null` alone for a `Promise<void>`,
                // which gives `null | undefined` (`Promise<void | null>`).
                ("catch", Some(arrow))
                    if nothing_body(arrow) == Some(true) && !self.cx.ty.is_bottom(t) =>
                {
                    match t == self.cx.ty.unit {
                        true => self.cx.ty.null_alone(),
                        false => self.cx.ty.option(t),
                    }
                }
                // `p.then(() => null)`: a `Promise<null>`.
                (_, Some(arrow)) if nothing_body(arrow) == Some(true) => self.cx.ty.null_alone(),
                _ => error,
            };
            let hint = self.cx.ty.intern(TyKind::FnPtr {
                params: params.clone(),
                ret,
                throws: error,
                rest: false,
            });
            // A named function taking more parameters than are passed, optional ones (or one
            // returning a value where none is expected): adapted as any callback is.
            let h = match self.callback_adapter(a, hint, super::callback::CallbackMode::Plain) {
                Some(h) => h,
                None => {
                    // Only the callback itself (an arrow), not one nested in another callee.
                    self.promise_callback = super::args::as_arrow(a).is_some();
                    let h = self.expr(a, Some(hint), Want::Move);
                    self.promise_callback = false;
                    h
                }
            };
            // A generic function value: instantiated at what the callback gets.
            let h = self.generic_callback(h, &params);
            if self.cx.ty.has_error(h.ty) {
                self.check_args_loose(&args[i + 1..]);
                return self.error_expr(span);
            }
            let Some(h) = self.callback_takes(h, &params) else {
                self.check_args_loose(&args[i + 1..]);
                return self.error_expr(span);
            };
            let ret = match self.cx.ty.kind(h.ty) {
                TyKind::FnPtr { ret, .. } => *ret,
                _ => {
                    let found = self.cx.display(h.ty);
                    self.cx.err(
                        format!("the callback of `{method}` must be a function, found `{found}`"),
                        h.span,
                    );
                    self.check_args_loose(&args[i + 1..]);
                    return self.error_expr(span);
                }
            };
            let returns_promise = self.cx.ty.promise_payload(ret).is_some();
            callbacks.push((h, returns_promise));
        }
        // One that may give a promise or not (`() => Promise<T> | undefined`).
        if (callbacks.iter()).any(|(h, _)| self.gives_promise_or_value(h.ty, h.span)) {
            let fs = callbacks.into_iter().map(|c| c.0).collect();
            return self.then_promise_or_value(method, recv, fs, (t, reason), span);
        }
        let all_async = callbacks.iter().all(|c| c.1);
        if callbacks.len() == 2 && callbacks[0].1 != callbacks[1].1 {
            self.cx.err(
                "the callbacks of `then(onFulfilled, onRejected)` must both return a promise or both return a value",
                span,
            );
            return self.error_expr(span);
        }
        // What each callback gives (its promise's value when it returns one) and throws (its
        // promise's error type too).
        let parts: Vec<(TyId, Option<TyId>)> = callbacks
            .iter()
            .map(|(h, _)| self.callback_parts(h.ty))
            .collect();
        let parts: Vec<(TyId, Option<TyId>)> = (parts.into_iter())
            .map(|(u, x)| (u, self.cx.assume_trap_vars_empty(x)))
            .collect();
        let never = self.cx.ty.never;
        // `then(f)` and `finally(h)` reject with what the promise rejects with and what the
        // callback throws: one type (the error types are type parameters of their own), their
        // union, to which the promise and the callback convert (`any` when either is `any`).
        let joined = |s: &mut Self, x: Option<TyId>| -> Result<(TyId, bool), ()> {
            // The callback's error-set variables (a call through a function value) as their
            // sets are known now, which the check assumes (`assume_vars_known`): the function
            // chosen (`promiseThen` or `promiseThenThrows`) is the one a check without
            // variables chooses, which finds those sets so far. When a set grows later, the
            // program is checked again with the solved sets.
            let x = s.cx.assume_vars_known(x);
            match x {
                None => Ok((e, false)),
                Some(x) if e == never || e == x => Ok((x, true)),
                Some(x) => match s.cx.error_union(&[e, x]) {
                    Some(j) => Ok((j, true)),
                    None => {
                        let (a, b) = (s.cx.display(e), s.cx.display(x));
                        s.cx.err(
                            format!("the callback of `{method}` throws `{b}` but the promise rejects with `{a}`"),
                            span,
                        );
                        Err(())
                    }
                },
            }
        };
        // The prelude function, its type arguments, the receiver's type, and the new promise's
        // value and error types.
        let (name, targs, recv_ty, value, err) = match (method, parts.as_slice()) {
            ("then", [(u, x)]) => {
                let Ok((j, throws)) = joined(self, *x) else {
                    return self.error_expr(span);
                };
                if throws && !self.callback_throws_as(&mut callbacks, j, all_async) {
                    return self.error_expr(span);
                }
                let name = match (all_async, throws) {
                    (false, false) if convert => "promiseConvert",
                    (false, false) => "promiseThen",
                    (false, true) => "promiseThenThrows",
                    (true, false) => "promiseThenAsync",
                    (true, true) => "promiseThenAsyncThrows",
                };
                let recv_ty = self.cx.ty.promise_rejecting(t, j);
                (name, vec![t, j, *u], recv_ty, *u, j)
            }
            ("then", [a, b]) => {
                let Some((u, f)) = self.then_else_types(&mut callbacks, *a, *b, all_async, span)
                else {
                    return self.error_expr(span);
                };
                let name = if all_async {
                    "promiseThenElseAsync"
                } else {
                    "promiseThenElse"
                };
                (name, vec![t, e, u, f], recv.ty, u, f)
            }
            ("catch", [(u, xg)]) if *u == self.cx.ty.unit && t != self.cx.ty.unit => {
                // A handler that returns nothing (`p.catch(() => {})`): TypeScript's
                // `Promise<T | void>`, which is a `T | undefined`.
                let g = xg.unwrap_or(never);
                let name = if all_async {
                    "promiseCatchVoidAsync"
                } else {
                    "promiseCatchVoid"
                };
                // Set from the prelude function's result type below (`T | undefined`, also when
                // `T` holds a nothing).
                (name, vec![t, e, g], recv.ty, t, g)
            }
            ("catch", [(u, xg)])
                if t == self.cx.ty.unit
                    && *u != t
                    && !self.cx.ty.is_bottom(*u)
                    && !holds_dynamic_deep(self.cx, *u, &mut FxHashSet::default()) =>
            {
                // A promise giving nothing and a handler giving a value
                // (`work().catch(() => "s")` for a `Promise<void>`): TypeScript's
                // `Promise<void | U>`, which is a `U | undefined`.
                let g = xg.unwrap_or(never);
                let v = self.cx.widened(*u);
                if !self.callback_gives(&mut callbacks, v, g, all_async) {
                    return self.error_expr(span);
                }
                let name = match all_async {
                    true => "promiseVoidCatchAsync",
                    false => "promiseVoidCatch",
                };
                (name, vec![e, v, g], recv.ty, v, g)
            }
            ("catch", [(u, xg)]) if self.cx.ty.is_bottom(t) && !self.cx.ty.is_bottom(*u) => {
                // A promise that never fulfills (`Promise.reject(e)`, a `then` whose callback
                // only throws): the new promise gives what the handler gives.
                let g = xg.unwrap_or(never);
                let name = if all_async {
                    "promiseCatchNeverAsync"
                } else {
                    "promiseCatchNever"
                };
                (name, vec![e, *u, g], recv.ty, *u, g)
            }
            // Not a value holding a dynamic one (`(e: any) => e`, `() => ({ x: v as any })`):
            // TypeScript's `Promise<T | any>` is a `Promise<any>`, and a `Promise<T | U>` with a
            // `U` holding `any` converts nothing, while a checked conversion to `T` would stop the
            // program at run time where the `any` holds another type.
            ("catch", [(u, xg)])
                if t != *u && !holds_dynamic_deep(self.cx, *u, &mut FxHashSet::default()) =>
            {
                // A handler that only throws (`p.catch((e) => { throw e; })`), or that gives a
                // value of the promise's value type (`undefined` for a `T | undefined`): the
                // promise's value type, as TypeScript types it (`Promise<T | U>` is `T` when
                // every `U` is a `T`); the handler converts to a function giving it.
                let g = xg.unwrap_or(never);
                let (ret, throws) = match all_async {
                    true => (self.cx.ty.promise_rejecting(t, g), never),
                    false => (t, g),
                };
                // A handler giving another type (`p.catch(() => [] as string[])`): TypeScript's
                // `Promise<T | U>`, as `p.then((v) => v, handler)` gives it.
                let mut join = false;
                if let Some((h, _)) = callbacks.first_mut() {
                    let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(h.ty).clone() else {
                        return self.error_expr(span);
                    };
                    let exp = self.cx.ty.intern(TyKind::FnPtr {
                        params,
                        ret,
                        throws,
                        rest,
                    });
                    let placeholder = self.error_expr(h.span);
                    let taken = std::mem::replace(h, placeholder);
                    match self.try_coerce(taken, exp) {
                        Ok(w) => *h = w,
                        Err(w) if self.cx.ty.is_bottom(*u) => {
                            self.report_mismatch(exp, &w);
                            return self.error_expr(span);
                        }
                        Err(w) => {
                            *h = w;
                            join = true;
                        }
                    }
                }
                if join && all_async {
                    // `p.catch(async () => "s")`: TypeScript's `Promise<T | U>`, the handler's
                    // promise adopted as `promiseCatchAsync` adopts it.
                    let v = self.cx.widened(*u);
                    if v != *u && !self.callback_gives(&mut callbacks, v, g, true) {
                        return self.error_expr(span);
                    }
                    ("promiseCatchOtherAsync", vec![t, e, v, g], recv.ty, t, g)
                } else if join {
                    // The join `then_else_types` makes, so the identity callback gives it.
                    let (wt, wu) = (self.cx.widened(t), self.cx.widened(*u));
                    let joined = self.cx.union_of(&[wt, wu], false, span);
                    let pass = self.passing_callback(t, joined, span);
                    callbacks.insert(0, (pass, false));
                    let parts = ((joined, None), (*u, *xg));
                    let Some((v, f)) =
                        self.then_else_types(&mut callbacks, parts.0, parts.1, false, span)
                    else {
                        return self.error_expr(span);
                    };
                    ("promiseThenElse", vec![t, e, v, f], recv.ty, v, f)
                } else {
                    let name = if all_async {
                        "promiseCatchAsync"
                    } else {
                        "promiseCatch"
                    };
                    (name, vec![t, e, g], recv.ty, t, g)
                }
            }
            ("catch", [(u, xg)]) => {
                if *u != t {
                    let (a, b) = (self.cx.display(t), self.cx.display(*u));
                    self.cx.err(
                        format!("the callback of `catch` must give the promise's value type `{a}`, found `{b}`"),
                        span,
                    );
                    return self.error_expr(span);
                }
                let g = xg.unwrap_or(never);
                let name = if all_async {
                    "promiseCatchAsync"
                } else {
                    "promiseCatch"
                };
                (name, vec![t, e, g], recv.ty, t, g)
            }
            (_, [(r, x)]) => {
                let Ok((j, throws)) = joined(self, *x) else {
                    return self.error_expr(span);
                };
                if throws && !self.callback_throws_as(&mut callbacks, j, all_async) {
                    return self.error_expr(span);
                }
                let name = match (all_async, throws) {
                    (false, false) => "promiseFinally",
                    (false, true) => "promiseFinallyThrows",
                    (true, false) => "promiseFinallyAsync",
                    (true, true) => "promiseFinallyAsyncThrows",
                };
                let recv_ty = self.cx.ty.promise_rejecting(t, j);
                (name, vec![t, j, *r], recv_ty, t, j)
            }
            _ => return self.error_expr(span),
        };
        let Some(Item::Def(d)) = self.cx.prelude.get(name).cloned() else {
            self.cx
                .err(format!("`{method}` needs the prelude (std/prelude)"), span);
            return self.error_expr(span);
        };
        // The promise has one owner: the call takes it, converted to the error type the new
        // promise rejects with. The callbacks are passed as they are.
        let recv = self.receiver(recv, None, PassMode::Owned, true);
        let recv = match self.try_coerce(recv, recv_ty) {
            Ok(h) => h,
            Err(h) => {
                self.report_mismatch(recv_ty, &h);
                return self.error_expr(span);
            }
        };
        let mut all = vec![recv];
        all.extend(callbacks.into_iter().map(|c| c.0));
        let mut value = value;
        let declared_value = name.starts_with("promiseCatchVoid")
            || name.starts_with("promiseVoidCatch")
            || name == "promiseCatchOtherAsync";
        if declared_value {
            let declared = self.cx.fn_info(d).ret;
            let declared = self.cx.subst(declared, &targs);
            if let TyKind::Promise(v, _) = *self.cx.ty.kind(declared) {
                value = v;
            }
        }
        let ret = self.cx.ty.promise_rejecting(value, err);
        self.note_async_args(d, &all);
        self.call_throws(d, &targs, ret, span);
        let kind = hir::ExprKind::Call {
            callee: hir::Callee::Def(d, targs),
            args: all,
        };
        self.mk(kind, ret, span)
    }
}

/// Is `arrow` (`() => null`, `() => undefined`, without a written result type) a function giving
/// only a nothing? `Some(true)` for `null`.
fn nothing_body(arrow: &ast::Expr) -> Option<bool> {
    let ast::ExprKind::Arrow {
        ret: None,
        is_async: false,
        body: ast::ArrowBody::Expr(body),
        ..
    } = &arrow.kind
    else {
        return None;
    };
    match body.kind {
        ast::ExprKind::Lit(ast::Lit::Null) => Some(true),
        ast::ExprKind::Lit(ast::Lit::Undefined) => Some(false),
        _ => None,
    }
}

/// Does a value of type `t` hold a dynamic value (`any`, `unknown`, `object`, `Function`) by
/// itself or through its parts: elements, fields, a union's members, type arguments, and a
/// function type's parameters and result?
fn holds_dynamic_deep(cx: &mut crate::ctx::Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    if cx.dynamic(t).is_some() {
        return true;
    }
    let parts: Vec<TyId> = match cx.ty.kind(t).clone() {
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Promise(x, _) => {
            vec![x]
        }
        TyKind::Map(k, v) | TyKind::Result(k, v) => vec![k, v],
        TyKind::Tuple(xs) => xs,
        TyKind::FnPtr {
            mut params, ret, ..
        } => {
            params.push(ret);
            params
        }
        TyKind::Adt(d, args) => {
            // A union's members (its def is an enum: no fields).
            if let Some(members) = cx.union_members(t) {
                return members.into_iter().any(|m| holds_dynamic_deep(cx, m, seen));
            }
            let fields: Vec<TyId> = cx
                .adt(d)
                .map_or(vec![], |a| a.fields.iter().map(|f| f.ty).collect());
            let fields: Vec<TyId> = fields.into_iter().map(|f| cx.subst(f, &args)).collect();
            args.into_iter().chain(fields).collect()
        }
        _ => vec![],
    };
    parts.into_iter().any(|x| holds_dynamic_deep(cx, x, seen))
}
