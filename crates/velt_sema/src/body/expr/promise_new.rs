//! `new Promise<T, E>((resolve, reject) => …)`: a call of the prelude's `promiseNew` (an executor
//! may leave out `reject`, or both), unless a class named `Promise` is in scope. `T` and `E` come from the
//! type arguments, else from the expected type. Without a written `E` the promise rejects with
//! what `reject` is called with and what the executor throws (#4047), as JavaScript's does: both
//! add to the errors of its site (`FnCx::open_reject`). Without any type, `promiseNew`'s own are
//! inferred from the executor.
//!
//! The executor must be an arrow-function literal: its `resolve` and `reject` are heap closures
//! the prelude makes, so the literal may keep them (`FnInfo::keeps_fn_params`).
//!
//! `Promise.withResolvers<T, E>()` (ES2024) is the same slot without an executor: a call of the
//! prelude's `promiseWithResolvers`, whose `resolve` and `reject` are fields of the result.
//! `Promise.resolve(v)` and `Promise.reject(e)` are calls of `promiseResolve` / `promiseReject`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    pub(super) fn promise_new(
        &mut self,
        class: &ast::TypeExpr,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let targs = promise_class(class)?;
        if self.lookup_item("Promise", class.span).is_some() {
            return None;
        }
        if executor_params(args).is_none() {
            self.cx.error(
                Diagnostic::error(
                    "the executor of `new Promise` must be an arrow function, as in `new Promise((resolve, reject) => …)`",
                    args.first().map_or(span, |a| a.span),
                )
                .with_note("`resolve` and `reject` are made by the compiler; only an arrow literal may keep them"),
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        }
        // Its `resolve` and `reject` are the prelude's (`throws::std_values`).
        self.note_executor_params(&args[0]);
        let hint = self.promise_hint(exp);
        let mut type_args = self.promise_type_args(class.span, targs, hint);
        // Without a written error type it rejects with what `reject` is called with.
        let mut pushed = false;
        if targs.len() < 2 && type_args.len() == 2 {
            (type_args[1], pushed) = self.open_reject(type_args[0], type_args[1], span);
        }
        let outer = self.open_executor.take();
        if pushed {
            self.open_executor = Some(unparen(&args[0]).span);
        }
        let mut call = self.prelude_call(
            "promiseNew",
            "new Promise",
            &type_args,
            &args[..1],
            hint,
            span,
        );
        self.open_executor = outer;
        if pushed {
            self.cx.fn_sites.rejects.pop();
        }
        self.finish_promise_new(&mut call, pushed.then_some(span));
        Some(call)
    }

    /// What is expected of a promise made where `exp` is: the promise of a union (`T | Promise<T>`,
    /// as in an async function's `return`), else `exp`.
    fn promise_hint(&mut self, exp: Option<TyId>) -> Option<TyId> {
        match exp.and_then(|t| self.promise_member(t)) {
            None => self.hint(exp),
            own => own,
        }
    }

    /// What is expected of `e`, returned from an async function of result `ret`: that, or for a
    /// promise made on the spot (`makes_promise`), whose type comes from here, either.
    pub(super) fn returned_hint(&mut self, e: &ast::Expr, ret: TyId) -> TyId {
        if !makes_promise(e) || self.cx.dynamic(ret).is_some() {
            return ret;
        }
        let promise = self.cx.ty.promise(ret);
        self.cx.union_of(&[ret, promise], false, e.span)
    }

    /// `Promise.withResolvers<T, E>()`: a call of the prelude's `promiseWithResolvers`. `T` and
    /// `E` come from the type arguments (`E` defaults to `never`), else from the expected type.
    pub(super) fn promise_with_resolvers(
        &mut self,
        targs: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let hint = self.hint(exp);
        let expected = hint
            .and_then(|h| self.field_of(h, "promise"))
            .map(|(_, t)| t);
        let mut type_args = self.promise_type_args(span, targs, expected);
        // Without a written error type it rejects with what `reject` is called with; `reject` is
        // called after this call, so its parameter stays registered.
        if targs.len() < 2 && type_args.len() == 2 {
            type_args[1] = self.open_reject(type_args[0], type_args[1], span).0;
        }
        if type_args.is_empty() {
            self.cx.err(
                "cannot infer the type of `Promise.withResolvers`: write `Promise.withResolvers<T>()` or `Promise.withResolvers<T, E>()`",
                span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        let what = "Promise.withResolvers";
        self.prelude_call("promiseWithResolvers", what, &type_args, args, hint, span)
    }

    /// `Promise.resolve(value)` / `Promise.reject(reason)`: calls of the prelude's
    /// `promiseResolve` (`promiseResolveVoid` without an argument: a `Promise<void>`) /
    /// `promiseReject`. As in TS, the one type argument is the promise's value type: for
    /// `reject` it comes from the type argument or the expected type, else it is `never`.
    /// `Promise.resolve(p)` of a promise is `p`.
    pub(super) fn promise_settled(
        &mut self,
        which: &str,
        targs: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if targs.len() > 1 {
            self.cx.err(
                format!("`Promise.{which}` takes at most 1 type argument"),
                span,
            );
        }
        let mut type_args: Vec<TyId> = targs.iter().take(1).map(|t| self.resolve(t)).collect();
        let hint = self.promise_hint(exp);
        let what = format!("Promise.{which}");
        if which == "resolve" {
            if args.is_empty() && type_args.is_empty() {
                return self.prelude_call("promiseResolveVoid", &what, &[], args, hint, span);
            }
            let [arg] = args else {
                return self.prelude_call("promiseResolve", &what, &type_args, args, hint, span);
            };
            return self.promise_resolve(arg, type_args.first().copied(), hint, span);
        }
        if type_args.is_empty() {
            // An expected `Promise<T>` whose `T` is still unknown (a generic parameter no
            // argument fixed yet, `settle(Promise.reject(e))`) says nothing: `never`, which the
            // call then infers for `T`, as `tsc` does (#4362).
            type_args.push(match hint.map(|h| self.cx.ty.kind(h)) {
                Some(&TyKind::Promise(t, _)) if !self.cx.ty.has_error(t) => t,
                _ => self.cx.ty.never,
            });
        }
        self.prelude_call("promiseReject", &what, &type_args, args, hint, span)
    }

    /// `Promise.resolve(arg)` (`Promise.resolve<T>(arg)` when `targ` is given): the argument may
    /// be a value or a promise, so it is checked first and the call built from its type. A promise is
    /// returned itself, as in JS (converted to the `Promise<T>` the type argument or the expected
    /// type asks for); a value becomes a call of the prelude's `promiseResolve`.
    fn promise_resolve(
        &mut self,
        arg: &ast::Expr,
        targ: Option<TyId>,
        hint: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let value = targ.or_else(|| match hint.map(|h| self.cx.ty.kind(h)) {
            Some(&TyKind::Promise(t, _)) => Some(t),
            _ => None,
        });
        // Expected while a call infers it (`Promise<T | false>`): the value types the promise by
        // itself (`Promise.resolve(7)` a `Promise<number>`, which then fixes `T`), as the unknown
        // part says nothing yet. A literal widens as TypeScript infers it (`Promise.resolve(false)`
        // a `Promise<boolean>`), so it fixes `T` too.
        let value = value.filter(|t| targ.is_some() || !self.cx.ty.has_error(*t));
        // The hint: `T` for an expression that is never a promise (a literal, an array, …),
        // else `Promise<T>`, so that `Promise.resolve(Promise.resolve(4))` checks its inner call
        // at the expected type.
        let arg_hint = value.map(|t| {
            if never_a_promise(arg) {
                t
            } else {
                self.cx.ty.promise(t)
            }
        });
        let h = self.expr(arg, arg_hint, Want::Move);
        if self.cx.ty.has_error(h.ty) {
            return self.error_expr(span);
        }
        // `Promise.resolve(a)` of widening literals is a `Promise<string>`: TypeScript widens its
        // `T`, inferred at the top level of the parameter but not of the result.
        let h = match value.is_none() && self.widening_expr(arg) {
            true => self.widen_value(h),
            false => h,
        };
        // `R | Promise<R>`: each promise member itself, each other member resolved.
        let h = match self.resolve_promise_union(h, value, span) {
            Ok(p) => return p,
            Err(h) => h,
        };
        let target = match (self.cx.ty.kind(h.ty), value) {
            (_, None) => None,
            (&TyKind::Promise(_, e), Some(t)) => Some(self.cx.ty.promise_rejecting(t, e)),
            (_, Some(t)) => Some(t),
        };
        let h = match target {
            Some(target) => match self.try_coerce(h, target) {
                Ok(h) => h,
                Err(h) => {
                    self.report_mismatch(target, &h);
                    return self.error_expr(span);
                }
            },
            None => h,
        };
        if matches!(self.cx.ty.kind(h.ty), TyKind::Promise(..)) {
            return h;
        }
        let Some(Item::Def(d)) = self.cx.prelude.get("promiseResolve").cloned() else {
            self.cx
                .err("`Promise.resolve` needs the prelude (std/prelude)", span);
            return self.error_expr(span);
        };
        let mut report = |s: &mut Self, _: &str, expected: TyId, found: &hir::Expr| {
            s.report_mismatch(expected, found);
        };
        self.call_checked(d, vec![h], span, &mut report)
    }

    /// `T` and `E` from the type arguments or the expected `Promise<T, E>` (`E` defaults to
    /// `never`).
    fn promise_type_args(
        &mut self,
        span: Span,
        targs: &[ast::TypeExpr],
        hint: Option<TyId>,
    ) -> Vec<TyId> {
        if targs.len() > 2 {
            self.cx
                .err("`Promise` takes at most 2 type arguments", span);
        }
        let mut type_args: Vec<TyId> = targs.iter().take(2).map(|t| self.resolve(t)).collect();
        if type_args.is_empty() {
            if let Some(&TyKind::Promise(t, e)) = hint.map(|h| self.cx.ty.kind(h)) {
                type_args = vec![t, e];
            }
        }
        if type_args.len() == 1 {
            type_args.push(self.cx.ty.never);
        }
        type_args
    }

    /// The executor literal may keep its parameters, and throws into the promise's site `site`.
    fn finish_promise_new(&mut self, call: &mut hir::Expr, site: Option<Span>) {
        let H::Call { args, .. } = &mut call.kind else {
            return;
        };
        if let Some(hir::Expr {
            kind: H::Closure(def),
            ..
        }) = args.first()
        {
            self.cx.fn_info_mut(*def).keeps_fn_params = true;
            if let Some(s) = site {
                self.cx.throws_into_promise(*def, s);
            }
        }
    }
}

/// Whether `e` is a kind of expression whose value is never a promise (parentheses allowed): a
/// literal, an array, an arithmetic operation, a conditional of such, ….
fn never_a_promise(e: &ast::Expr) -> bool {
    use ast::{BinaryOp as B, ExprKind as E};
    match &e.kind {
        E::Paren(inner) => never_a_promise(inner),
        E::Cond { then, els, .. } => never_a_promise(then) && never_a_promise(els),
        E::Binary {
            op: B::And | B::Or | B::Nullish,
            lhs,
            rhs,
        } => never_a_promise(lhs) && never_a_promise(rhs),
        E::Lit(_)
        | E::Template { .. }
        | E::Unary { .. }
        | E::Binary { .. }
        | E::Update { .. }
        | E::Arrow { .. }
        | E::Function(_)
        | E::Array(_)
        | E::NumArray(_)
        | E::Object(_) => true,
        _ => false,
    }
}

/// Is `e` a promise made on the spot whose type comes from where it stands: `new Promise(…)`,
/// `Promise.resolve(…)` or `reject`, or an `a ?? b` that may give one?
fn makes_promise(e: &ast::Expr) -> bool {
    use ast::{BinaryOp as B, ExprKind as E};
    match &unparen(e).kind {
        E::New { class, .. } => promise_class(class).is_some_and(|targs| targs.is_empty()),
        E::Call { callee, .. } => matches!(&callee.kind, E::Member { object, prop, .. }
            if matches!(prop.name.as_str(), "resolve" | "reject")
                && matches!(&object.kind, E::Ident(name) if name.name == "Promise")),
        E::Binary {
            op: B::Or | B::Nullish,
            rhs,
            ..
        } => makes_promise(rhs),
        _ => false,
    }
}

/// The type arguments of `Promise<…>` if `class` names `Promise`.
fn promise_class(class: &ast::TypeExpr) -> Option<&[ast::TypeExpr]> {
    let ast::TypeExprKind::Named { path, args } = &class.kind else {
        return None;
    };
    match path.as_slice() {
        [name] if name.name == "Promise" => Some(args),
        _ => None,
    }
}

/// `e` out of its parentheses.
fn unparen(mut e: &ast::Expr) -> &ast::Expr {
    while let ast::ExprKind::Paren(inner) = &e.kind {
        e = inner;
    }
    e
}

/// The parameter count (0 to 2) of the one argument if it is an arrow literal (parentheses
/// allowed).
fn executor_params(args: &[ast::Expr]) -> Option<usize> {
    let [arg] = args else { return None };
    match &unparen(arg).kind {
        ast::ExprKind::Arrow { params, .. } if params.len() <= 2 => Some(params.len()),
        _ => None,
    }
}
