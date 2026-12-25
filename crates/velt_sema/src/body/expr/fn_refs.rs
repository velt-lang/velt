//! Named functions as values: their entry, type arguments, function type and errors.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::FnKind;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// A named function used as a value; generic ones take their type args from `exp`.
    pub(super) fn fn_ref(&mut self, d: DefId, id: &ast::Ident, exp: Option<TyId>) -> hir::Expr {
        let span = id.span;
        let f = self.cx.fn_info(d);
        if f.intrinsic.is_some() {
            let what = format!("intrinsic `{}` cannot be used as a value", f.name);
            self.cx.error(
                Diagnostic::error(what, span)
                    .with_note("the compiler emits each call of it in place: call it directly"),
            );
            return self.error_expr(span);
        }
        if crate::decorators::decl_of(f).is_some() {
            self.reject_decorator_value(&id.name, span);
            return self.error_expr(span);
        }
        if f.kind == FnKind::Extern {
            self.cx.err(
                format!("external function `{}` cannot be used as a value", id.name),
                span,
            );
            return self.error_expr(span);
        }
        if self.gated_value(d, &id.name, span)
            || self.type_test_value(d, &id.name, span)
            || self.reject_unsafe_value(d, &id.name, span)
            || self.gpu_code_value(d, span)
        {
            return self.error_expr(span);
        }
        let f = self.cx.fn_info(d);
        let slots = vec![None; f.generics.len()];
        // A generic function where a generic function value is expected, or where no function
        // type to instantiate it at is: the value of its own generic function type (#943).
        // Where an `any` is expected it is instantiated at `any` (`fn_ref_slots`).
        let to_any =
            self.hint(exp).and_then(|t| self.cx.dynamic(t)) == Some(crate::any::Dynamic::Any);
        if !slots.is_empty() && !to_any {
            let want = self.hint(exp).filter(|t| self.cx.is_generic_fn(*t));
            // Without an expected type, an overloaded function is its implementation (and has
            // no one generic type of its own).
            let own = |s: &mut Self| match s.overloaded(d) {
                true => None,
                false => s.own_generic_type(d, exp, span),
            };
            if let Some(g) = want.or_else(|| own(self)) {
                return self.generic_fn_value(d, id, g);
            }
        }
        if let Some(h) = self.generator_value(d, None, &slots, exp, span) {
            return h;
        }
        self.fn_ref_slots(d, &id.name, slots, exp, span)
    }

    /// The function named function `d` is as a value, with its result and whether it is async:
    /// `d`'s entry that fills in its defaults (`any_defaults::value_entry`), or `d`. An async
    /// function's entry returns the promise its call does, and is no async function itself.
    pub(crate) fn fn_value_def(&mut self, d: DefId, span: Span) -> (DefId, TyId, bool) {
        let ret = crate::body::returns::ret_of(self.cx, d, span);
        let is_async = self.cx.fn_info(d).is_async;
        let promise = match is_async {
            true => self.async_call_ret(d, ret),
            // A generator's errors are its result's `E`, as `fn_value_type` gives them.
            false if self.is_generator_fn(d) => {
                let at = self.cx.fn_info(d).name_span;
                let never = self.cx.ty.never;
                let e = crate::body::returns::throws_now(self.cx, d, &[], at).unwrap_or(never);
                self.cx.with_generator_error(ret, e)
            }
            false => ret,
        };
        let entry = crate::any_defaults::value_entry(self.cx, d, promise);
        match entry == d {
            true => (d, ret, is_async),
            false => (entry, promise, false),
        }
    }

    /// Function `d` (named `name` in messages) used as a value: the type arguments in `slots`,
    /// the others from `exp`.
    pub(crate) fn fn_ref_slots(
        &mut self,
        d: DefId,
        name: &str,
        mut slots: Vec<Option<TyId>>,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let given: Vec<bool> = slots.iter().map(Option::is_some).collect();
        self.reject_unsafe_value(d, name, span);
        let (entry, ret, is_async) = self.fn_value_def(d, span);
        let params = (self.cx.fn_info(entry).params.iter())
            .map(|p| p.ty)
            .collect::<Vec<_>>();
        // What the value throws: the function's errors and its defaults' (the entry's).
        let fn_ty = self.fn_value_type(entry, params, ret, is_async);
        if let Some(e) = self.hint(exp) {
            self.cx.match_taken(fn_ty, e, &mut slots);
            // Called through an `any`, each call passes `any`s: the type parameters are `any`.
            if self.cx.dynamic(e) == Some(crate::any::Dynamic::Any) {
                slots.iter_mut().for_each(|s| *s = s.or(Some(e)));
            }
        }
        let args = self.fn_value_args(d, name, (&slots, &given), span);
        if !slots.contains(&None) && args.contains(&self.cx.ty.error) {
            return self.error_expr(span); // a broken bound, reported
        }
        // One that gives back a wrapper of what it is given (`p.then(limited)`, #6841).
        let functions = |t: &TyId| matches!(self.cx.ty.kind(*t), TyKind::FnPtr { .. });
        let args: Vec<TyId> = match args.iter().any(functions) {
            true => {
                let c = self.fn_callable(d, name.to_string(), span);
                let mut wrapped: Vec<Option<TyId>> = args.into_iter().map(Some).collect();
                self.wrapper_errors(&c, &mut wrapped, span);
                wrapped.into_iter().flatten().collect()
            }
            false => args,
        };
        let ty = self.cx.subst(fn_ty, &args);
        let ty = self.fn_value_errors(d, &args, ty, exp, span);
        crate::any_defaults::note_fn_value(self.cx, entry, &args, span);
        self.mk(H::FnRef(entry, args), ty, span)
    }

    /// The function type of named function `d` used as a value, with what it is known to throw
    /// (an async function's promise rejects with it).
    pub(crate) fn fn_value_type(
        &mut self,
        d: DefId,
        params: Vec<TyId>,
        ret: TyId,
        is_async: bool,
    ) -> TyId {
        let never = self.cx.ty.never;
        let (ret, throws) = if is_async {
            (self.async_call_ret(d, ret), never)
        } else if self.is_generator_fn(d) {
            // Calling a generator only creates it: its errors are the result's `E`.
            let at = self.cx.fn_info(d).name_span;
            let e = crate::body::returns::throws_now(self.cx, d, &[], at).unwrap_or(never);
            (self.cx.with_generator_error(ret, e), never)
        } else {
            let at = self.cx.fn_info(d).name_span;
            let throws = crate::body::returns::throws_now(self.cx, d, &[], at).unwrap_or(never);
            (ret, throws)
        };
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: crate::body::defaults::has_rest(self.cx, d),
        })
    }

    /// A synchronous function value takes the error type the context expects when it throws
    /// less (lowering's function-value thunk converts its errors); the final error type of `d`
    /// is checked against the one used here.
    pub(super) fn fn_value_errors(
        &mut self,
        d: DefId,
        args: &[TyId],
        ty: TyId,
        exp: Option<TyId>,
        span: Span,
    ) -> TyId {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(ty).clone()
        else {
            return ty;
        };
        let wanted = match self.hint(exp).map(|e| self.cx.ty.kind(e).clone()) {
            Some(TyKind::FnPtr { throws: t, .. }) if !self.cx.ty.has_error(t) => Some(t),
            _ => None,
        };
        let never = self.cx.ty.never;
        let fits = |s: &mut Self, w: TyId| {
            let (w, t) = (s.cx.canon_error(Some(w)), s.cx.canon_error(Some(throws)));
            s.cx.error_outside(w, t).is_none()
        };
        let is_generator = self.is_generator_fn(d);
        let is_async = self.cx.fn_info(d).is_async || is_generator;
        let throws = match wanted {
            Some(w) if !is_async && fits(self, w) => w,
            _ => throws,
        };
        let observed = if is_generator {
            self.cx
                .generator_result(ret)
                .and_then(|(_, a)| a.get(1).copied())
        } else if is_async {
            self.cx.ty.promise_error(ret)
        } else {
            Some(throws)
        };
        self.throw_check(crate::throws::ThrowCheck {
            srcs: vec![crate::defs::ThrowSrc::Call(d, args.to_vec(), span)],
            observed: observed.filter(|t| *t != never),
            exact: is_async,
            span,
        });
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }
}
