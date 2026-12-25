//! The signature a call is checked against (`super::call`): a declared function's, and the type
//! arguments the call writes.

use velt_common::Span;
use velt_syntax::ast;

use super::args::Callable;
use super::error_slots::error_only;
use crate::body::FnCx;
use crate::hir::{self, Callee, DefId, ExprKind as H, TyId};

/// How the names of velt/gpu's functions begin.
const GPU: &str = velt_common::std_dir!(gpu);

impl FnCx<'_, '_> {
    /// The signature of function `d` called at `span` (its result inferred first if needed).
    pub(crate) fn fn_callable(&mut self, d: DefId, what: String, span: Span) -> Callable {
        self.check_unsafe_call(d, &what, span);
        crate::body::defaults::param_defaults(self.cx, d);
        let ret = crate::body::returns::ret_of(self.cx, d, span);
        let async_call = self.rejects_through_promise(d);
        let f = self.cx.fn_info(d);
        // velt/gpu's numbers are those of a graphics card, which `1.5` is no `i32` of.
        let js_numbers = self.cx.scopes[f.module].is_std
            && !self.cx.scopes[self.module].is_std
            && !f.name.starts_with(GPU);
        let js_api = self.is_js_api(d);
        let positions = js_numbers && super::numbers::is_simd_method(&f.name);
        let rest = crate::body::defaults::has_rest(self.cx, d);
        let mut c = Callable {
            what,
            params: self.cx.declared_params(d),
            ret,
            slot_names: f.generics.names.clone(),
            bounds: f.generics.bounds.clone(),
            constraints: f.generics.constraints.clone(),
            js_numbers,
            positions,
            js_api,
            rest,
            defaults: f.generics.defaults.clone(),
            consts: f.generics.consts.clone(),
        };
        if async_call {
            c.ret = self.async_call_ret(d, c.ret);
        }
        if self.is_generator_fn(d) {
            let span = self.cx.fn_info(d).name_span;
            c.ret = self.generator_call_ret(d, c.ret, span);
        }
        c
    }

    /// The type of call `e` when its callee's written result type and its written type arguments
    /// give it, whatever the arguments are (`f<A>(…)`, the other type parameters at their
    /// defaults): nothing of the check is kept but the type. TypeScript types a constant whose
    /// initializer reads it in a closure the same way (`const C = f<P>(() => C)`).
    pub(crate) fn written_call_type(&mut self, e: &ast::Expr) -> Option<TyId> {
        let ast::ExprKind::Call {
            callee, type_args, ..
        } = &e.kind
        else {
            return None;
        };
        let ast::ExprKind::Ident(id) = &callee.kind else {
            return None;
        };
        if type_args.is_empty() {
            return None;
        }
        let Some(crate::ctx::Item::Def(d)) = self.cx.lookup_item(self.module, &id.name) else {
            return None;
        };
        let f = self.cx.try_fn(d)?;
        if !matches!(f.ret_source, crate::defs::RetSource::Known)
            || f.is_async
            || f.is_generator
            || self.overloaded(d)
        {
            return None;
        }
        let diags = self.cx.diags.len();
        let c = self.fn_callable(d, String::new(), e.span);
        let mut slots = vec![None; c.slot_names.len()];
        let n = slots.len();
        let spans = self.explicit_type_spans.take();
        self.explicit_type_args(&mut slots, n, type_args, (&c.defaults, &c.params), e.span);
        self.explicit_type_spans = spans;
        let clean = self.cx.diags.len() == diags;
        self.cx.diags.truncate(diags);
        let slots: Vec<TyId> = slots.into_iter().collect::<Option<_>>().filter(|_| clean)?;
        let ret = self.cx.subst(c.ret, &slots);
        (!self.cx.ty.has_error(ret)).then_some(ret)
    }

    /// Is `t`, a type argument too many, the errors a function of std was given until it took none
    /// (`taskScope<i64, never>(…)`): `never`, or a class extending `Error`?
    fn names_errors(&mut self, t: &ast::TypeExpr) -> bool {
        if !crate::throws::common::common().types {
            return false;
        }
        let t = self.resolve(t);
        t == self.cx.ty.never
            || crate::error_message::error_class(self.cx, t).is_some()
            || self.is_error_union(t)
    }

    /// Explicit `<T, U>` type args fill the trailing `own` slots. Slots they leave out take
    /// their `defaults` (`f<number>()` of `function f<A, B = A[]>()`), as in TypeScript: not
    /// inferred. They may also leave out a type parameter that only says what a callback throws
    /// (the `E` of `reduce<A, E>`, where TypeScript's `reduce<U>` has none): it stays inferred.
    pub(super) fn explicit_type_args(
        &mut self,
        slots: &mut [Option<TyId>],
        own: usize,
        mut type_args: &[ast::TypeExpr],
        (defaults, params): (&[Option<TyId>], &[crate::defs::ParamSig]),
        span: Span,
    ) {
        if type_args.is_empty() {
            return;
        }
        let start = slots.len() - own;
        let required = (start..slots.len())
            .rposition(|k| {
                let in_throws = params.iter().any(|p| error_only(self.cx, p.ty, k as u32));
                defaults.get(k).is_none_or(|d| d.is_none()) && !in_throws
            })
            .map_or(0, |i| i + 1);
        if type_args.len() < required || type_args.len() > own {
            let expected = match required == own {
                true => format!("{own}"),
                false => format!("{required} to {own}"),
            };
            let mut d = velt_common::Diagnostic::error(
                format!(
                    "expected {expected} type argument(s), found {}",
                    type_args.len()
                ),
                span,
            );
            let errors = type_args.len() == own + 1
                && type_args.last().is_some_and(|t| self.names_errors(t));
            if errors {
                d = d.with_note(
                    "no type argument names what is thrown: leave the last one out, and test the error where it is caught (`if (e instanceof MyError)`)",
                );
            }
            self.cx.error(d);
            if !errors {
                return;
            }
            // The others are what the call is checked with.
            type_args = &type_args[..own];
        }
        for (i, t) in type_args.iter().enumerate() {
            slots[start + i] = Some(self.resolve(t));
        }
        let spans = type_args
            .iter()
            .enumerate()
            .map(|(i, t)| (start + i, t.span));
        self.explicit_type_spans = Some((span, spans.collect()));
        for k in start + type_args.len()..slots.len() {
            let Some(Some(d)) = defaults.get(k) else {
                break;
            };
            let Some(before) = slots[..k].iter().copied().collect::<Option<Vec<TyId>>>() else {
                break;
            };
            slots[k] = Some(self.cx.subst(*d, &before));
        }
    }

    pub(in crate::body) fn fn_call(
        &mut self,
        d: DefId,
        name: &str,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        // `@variant`: the argument shows the call can take the plainer function.
        let d = match &self.cx.fn_info(d).variant {
            Some(v) if v.passes(args) => v.plain,
            _ => d,
        };
        if let Some(decl) = self.cx.fn_info(d).intrinsic {
            return self.intrinsic_call(d, decl, type_args, args, exp, span);
        }
        if self.cx.gpu.code == Some(d) {
            return self.gpu_code_call(d, type_args, args, span);
        }
        if self.takes_this(d) {
            return self.this_fn_call(d, name, None, type_args, args, exp, span);
        }
        self.check_gated_call(d, name, span);
        if let Some(h) = self.as_type_call(d, type_args, args, span) {
            return h;
        }
        if self.cx.fn_info(d).c.as_ref().is_some_and(|c| c.variadic) {
            return self.c_variadic_call(d, name, args, exp, span);
        }
        let c = self.fn_callable(d, format!("function `{name}`"), span);
        let n = c.slot_names.len();
        let mut slots = vec![None; n];
        self.explicit_type_args(&mut slots, n, type_args, (&c.defaults, &c.params), span);
        self.std_callback_arg(d, args);
        self.system_args = self.cx.fn_info(d).has_buffer_params();
        self.c_args = self.c_call_of(d);
        self.guard_async_defaults = self.async_fn(d);
        let ck = self.check_call(&c, slots, args, exp, span);
        self.void_task = None;
        self.task_callback = None;
        // `globalThis.structuredClone` past a local of that name too (its name is the hidden
        // global's).
        let global = crate::global_this::global_spelling(name);
        if global == "structuredClone" && Some(d) == self.cx.prelude_fn(global) {
            if let Some(a) = ck.args.first() {
                self.check_structured_clone(a.ty, a.span);
            }
        }
        // An async C function given a `NativeHandle`: its wrapper that takes handles (#4977).
        let (d, args) = match self.c_async_handles(d, &ck.args) {
            Some((v, held)) => (v, held),
            None => (d, ck.args),
        };
        self.note_async_args(d, &args);
        self.call_throws(d, &ck.type_args, ck.ret, span);
        let kind = H::Call {
            callee: Callee::Def(d, ck.type_args),
            args,
        };
        let call = self.mk(kind, ck.ret, span);
        self.guarded_call(call, ck.guard)
    }
}
