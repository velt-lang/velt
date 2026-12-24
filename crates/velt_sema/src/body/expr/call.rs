//! Calls: dispatch on the callee's shape (builtin, named function, static method, enum variant,
//! `super`, method on a value, function value) and building the HIR call.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use super::error_slots::error_only;
use super::eval_effects::Effects;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::defs::{DefInfo, ParamSig};
use crate::hir::{self, Callee, DefId, ExprKind as H, PassMode, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    #[allow(clippy::too_many_arguments)] // mirrors `ExprKind::Call` plus the checking context
    pub(crate) fn call(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        optional: bool,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        // A property called as a method gets the object as `this` in Node
        // (`crate::iface_method_values`); a class's own method is no literal's property.
        let names = self.method_call_names(callee);
        let mark = self.as_is_spans.len();
        self.mark_written_parts(callee, args);
        // `[async () => …] satisfies Load[]`: stored where the type is written, as by `as`.
        let satisfied = match (&callee.kind, type_args, args) {
            (ast::ExprKind::Ident(f), [t], [a]) if f.name == velt_common::std_hook!(satisfies) => {
                Some((a.span, t.span))
            }
            _ => None,
        };
        self.cx.fn_sites.value_args.extend(satisfied);
        let outer = self.note_never_args(args);
        let h = (self.never_callee(callee, span))
            .unwrap_or_else(|| self.call_unnoted(callee, type_args, args, optional, exp, span));
        self.f.never_args = outer;
        if satisfied.is_some() {
            self.cx.fn_sites.value_args.pop();
        }
        self.as_is_spans.truncate(mark);
        self.note_method_call(names, &h);
        self.note_moved_elements(callee);
        h
    }

    #[allow(clippy::too_many_arguments)] // as `call`
    fn call_unnoted(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        optional: bool,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if optional {
            if let Some(h) = self.promise_member_optional_call(callee, args, span) {
                return h;
            }
        }
        if optional && !self.is_method_member(callee) {
            return self.chain_with(exp, callee, span, |s, f| s.call_value(f, args, span));
        }
        if !optional {
            // `xs.map((x, i, arr) => …)`: the callback's array parameter (#1441).
            let h = self.array_param_callback(callee, type_args, args, exp, span);
            if let Some(h) = h {
                return h;
            }
        }
        if let Some(h) = self.checked_key_call(callee, type_args, args, span) {
            return h;
        }
        if let Some(h) = self.generated_arm(callee, args, span) {
            return h;
        }
        if let Some(h) = self.generated_construct(callee, type_args, args, span) {
            return h;
        }
        if let Some(h) = self.generated_member(callee, type_args, args, span) {
            return h;
        }
        if let Some(h) = self.generated_key_order(callee, args, span) {
            return h;
        }
        if let Some(h) = self.generated_set_key_order(callee, args, span) {
            return h;
        }
        if let Some(callee) = self.without_namespace(callee) {
            return self.call(&callee, type_args, args, false, exp, span);
        }
        if let Some(h) = self.math_trunc_div(callee, args, span) {
            return h;
        }
        if let Some(h) = self.math_int32_call(callee, args, span) {
            return h;
        }
        if let Some(h) = self.math_minmax_call(callee, args, span) {
            return h;
        }
        if let Some(h) = self.dynamic_is_array_call(callee, args, span) {
            return h;
        }
        if let Some(h) = self.dynamic_number_test(callee, args, span) {
            return h;
        }
        if let Some(h) = self.object_helper_call(callee, type_args, args, span) {
            return h;
        }
        if let Some(h) = self.object_builtin_call(callee, type_args, args, exp, span) {
            return h;
        }
        if let Some(h) = self.call_apply(callee, type_args, args, exp, span) {
            return h;
        }
        if let Some(h) = self.json_stringify_layout(callee, type_args, args, span) {
            return h;
        }
        if let Some(h) = self.bound_method_call(callee, args, exp, span) {
            return h;
        }
        match &callee.kind {
            ast::ExprKind::Paren(inner) if !matches!(inner.kind, ast::ExprKind::Arrow { .. }) => {
                self.call(inner, type_args, args, false, exp, span)
            }
            ast::ExprKind::Super => self.super_ctor_call(args, span),
            ast::ExprKind::Ident(id) if !self.is_local_name(&id.name) => {
                if self.cx.has_overloads {
                    if let Some(h) = self.overloaded_call(id, type_args, args, exp, span) {
                        return h;
                    }
                }
                self.named_call(id, type_args, args, exp, span)
            }
            // `it.return(undefined)`: TypeScript's `return(value)` takes the generator's return
            // value; Velt's `return()` has none, and `undefined` is what leaving it out passes.
            ast::ExprKind::Member {
                object,
                prop,
                optional,
            } if self.iteration_return(object, prop, args) == Some(true) => {
                self.member_call(object, prop, *optional, type_args, &[], exp, span)
            }
            // `it.return(value)`: Velt's iterator results have no room for the value yet (#4497);
            // said so, and checked as `return()`.
            ast::ExprKind::Member {
                object,
                prop,
                optional,
            } if self.iteration_return(object, prop, args) == Some(false) => {
                self.check_args_loose(args);
                self.cx.error(
                    Diagnostic::error(
                        "`return(value)` can't pass a value to an iterator yet: its result has no \
                         room for one (#4497)",
                        span,
                    )
                    .with_note(
                        "call `return()` to close it; through `any`, `(it as any).return(value)` \
                         gives `{ value, done: true }` as in JavaScript",
                    ),
                );
                self.member_call(object, prop, *optional, type_args, &[], exp, span)
            }
            ast::ExprKind::Member {
                object,
                prop,
                optional,
            } => self.member_call(object, prop, *optional, type_args, args, exp, span),
            // `o[KEY]()` with a symbol key: the method (or function field) the symbol names.
            ast::ExprKind::Index {
                object,
                index,
                more,
                optional,
            } if more.is_empty() && self.symbol_key_of(index).is_some() => {
                let prop = ast::Ident {
                    name: self.symbol_key_of(index).unwrap_or_default(),
                    span: index.span,
                };
                self.member_call(object, &prop, *optional, type_args, args, exp, span)
            }
            // `x["m"](…)` of a dynamic `x`: the member call `x.m(…)`.
            ast::ExprKind::Index {
                object,
                index,
                more,
                optional,
            } if more.is_empty() && self.literal_dynamic_key(object, index, args).is_some() => {
                let prop = ast::Ident {
                    name: self
                        .literal_dynamic_key(object, index, args)
                        .unwrap_or_default(),
                    span: index.span,
                };
                self.member_call(object, &prop, *optional, type_args, args, exp, span)
            }
            _ => {
                let f = match &callee.kind {
                    ast::ExprKind::Paren(inner) => self.immediate_closure(inner),
                    _ => self.receiver_expr(callee),
                };
                let f = self.record_present_callee(f, callee);
                self.note_computed_call(callee, &f);
                self.call_value_with(f, type_args, args, exp, span)
            }
        }
    }

    /// The string literal `index` as the member of `object`, a variable or a path of fields of type
    /// `any`, for a call with `args`. Not an array index (`fs["1"](…)`), which reads an element,
    /// and not where an argument has an effect or reads what one could change: JavaScript reads
    /// the member first, and a getter, a `get` trap or an assignment to the member shows the order,
    /// where the member call evaluates its arguments first.
    pub(super) fn literal_dynamic_key(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
        args: &[ast::Expr],
    ) -> Option<String> {
        let ast::ExprKind::Lit(ast::Lit::Str(key)) = &index.kind else {
            return None;
        };
        if (key.parse::<u32>()).is_ok_and(|i| i.to_string() == *key) {
            return None;
        }
        let t = self.peek_ty(object)?;
        let any = self.cx.dynamic(t) == Some(crate::any::Dynamic::Any);
        (any && args.iter().all(|a| self.effects(a) == Effects::Constant)).then(|| key.clone())
    }

    /// Is this `it.return(v)` with one argument on a generator or an iterator of the prelude:
    /// `Some(true)` for `it.return(undefined)` (issue #1144), `Some(false)` for another value?
    fn iteration_return(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
    ) -> Option<bool> {
        let [arg] = args else {
            return None;
        };
        if prop.name != "return" {
            return None;
        }
        let undefined = crate::body::narrow::nothing_word(arg) == Some("undefined");
        let t = self.peek_ty(object)?;
        let d = match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) | TyKind::Dyn(d, _) => *d,
            _ => return None,
        };
        const PROTOCOL: [&str; 7] = [
            "Generator",
            "AsyncGenerator",
            "Iterator",
            "AsyncIterator",
            "IterableIterator",
            "AsyncIterableIterator",
            "IteratorObject",
        ];
        PROTOCOL
            .iter()
            .any(|n| matches!(self.cx.prelude.get(*n), Some(Item::Def(p)) if *p == d))
            .then_some(undefined)
    }

    /// `name(args)` where `name` is not a local.
    pub(super) fn named_call(
        &mut self,
        id: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        match self.lookup_item(&id.name, id.span) {
            Some(Item::Def(d)) => match &self.cx.info[d.0 as usize] {
                DefInfo::Fn(_) if self.cx.prelude_fn("Number") == Some(d) => {
                    self.number_call(d, args, span)
                }
                DefInfo::Fn(_) => self.fn_call(d, &id.name, type_args, args, exp, span),
                DefInfo::Adt(_) if self.cx.prelude_adt("String") == Some(d) => {
                    self.string_call(args, span)
                }
                DefInfo::Adt(_) if self.is_bigint_class(d) => self.bigint_call(id, args, span),
                DefInfo::Adt(_) if self.is_class_def(d) => {
                    self.cx.error(
                        Diagnostic::error(format!("`{}` is a class", id.name), id.span)
                            .with_note(format!("create instances with `new {}(...)`", id.name)),
                    );
                    self.check_args_loose(args);
                    self.error_expr(span)
                }
                _ => {
                    let f = self.with_payload_at(id.span, |s| s.ident_expr(id, None, Want::Borrow));
                    self.call_value_with(f, type_args, args, exp, span)
                }
            },
            _ => self.builtin_call(id, type_args, args, exp, span),
        }
    }

    /// The signature of function `d` called at `span` (its result inferred first if needed).
    pub(crate) fn fn_callable(&mut self, d: DefId, what: String, span: Span) -> Callable {
        self.check_unsafe_call(d, &what, span);
        crate::body::defaults::param_defaults(self.cx, d);
        let ret = crate::body::returns::ret_of(self.cx, d, span);
        let async_call = self.rejects_through_promise(d);
        let f = self.cx.fn_info(d);
        let js_numbers = self.cx.scopes[f.module].is_std && !self.cx.scopes[self.module].is_std;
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

    /// Explicit `<T, U>` type args fill the trailing `own` slots. Slots they leave out take
    /// their `defaults` (`f<number>()` of `function f<A, B = A[]>()`), as in TypeScript: not
    /// inferred. They may also leave out a type parameter that only says what a callback throws
    /// (the `E` of `reduce<A, E>`, where TypeScript's `reduce<U>` has none): it stays inferred.
    pub(super) fn explicit_type_args(
        &mut self,
        slots: &mut [Option<TyId>],
        own: usize,
        type_args: &[ast::TypeExpr],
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
            self.cx.err(
                format!(
                    "expected {expected} type argument(s), found {}",
                    type_args.len()
                ),
                span,
            );
            return;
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

    /// Call through a function value (`TyKind::FnPtr`).
    pub(crate) fn call_value(&mut self, f: hir::Expr, args: &[ast::Expr], span: Span) -> hir::Expr {
        self.cx.reject_called(f.ty);
        if self.too_few_for_bound(f.ty, args, span) {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        let f = self.bound_callee(f);
        let f = match self.dynamic_apply(f, args, span) {
            Ok(h) => return h,
            Err(f) => f,
        };
        // An overloaded function's value (`overload_sets`).
        let f = match self.overload_set_call("", f, &[], args, None, span) {
            Ok(h) => return h,
            Err(f) => f,
        };
        // A generic function value: a call of its interface's one method (`crate::generic_fns`).
        if let Some(g) = self.cx.generic_sig(f.ty) {
            let s = super::iface_call::IfaceSlot {
                on_param: false,
                iface: g.iface,
                iface_args: g.args,
                slot: 0,
                method: g.method,
                rest: g.rest,
            };
            return self.iface_call(f, s, &[], args, None, span);
        }
        // A function in `shared(...)`: every thread may call it without a lock, each call on its
        // own copy of what the function captured, sync or async (velt_vir callee.rs
        // `shared_call_env`). What would change a capture is refused (`ownership::local_async`).
        if let TyKind::Shared(inner) = *self.cx.ty.kind(f.ty) {
            if matches!(self.cx.ty.kind(inner), TyKind::FnPtr { .. }) {
                let mut held = f;
                set_place_mode(&mut held, UseMode::Borrow);
                let read = H::Call {
                    callee: Callee::Intrinsic(hir::Intrinsic::SharedRead),
                    args: vec![held],
                };
                let view = self.mk(read, inner, span);
                return self.call_value(view, args, span);
            }
        }
        // A function with properties (#921): a call of the function it holds. One whose call
        // takes only `never` (`never_call`) can't be called without an argument (a rest of
        // `never` takes none); with arguments, each must be `never`, which the call's own check
        // tests (a call of `never` values type-checks, as in tsc).
        if args.is_empty() && self.cx.never_call(f.ty) {
            let shown = self.cx.display(f.ty);
            self.cx.err(
                format!("a value of type `{shown}` can't be called: its call signature takes only `never`"),
                span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        if self.cx.is_callable_object(f.ty) {
            return match self.call_of_callable(f, span) {
                Some(f) => self.call_value(f, args, span),
                None => self.error_expr(span),
            };
        }
        // A C function pointer (`CFunction<F>`, #2187 step 5).
        let f = match self.c_function_call(f, args, span) {
            Ok(h) => return h,
            Err(f) => f,
        };
        let (params, ret, throws, rest) = match self.cx.ty.kind(f.ty).clone() {
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => (params, ret, throws, rest),
            TyKind::Error | TyKind::Never => {
                // The arguments are checked, and never evaluated: the callee gives no function.
                self.check_args_loose(args);
                return self.bottom_operand(vec![], f, span);
            }
            _ => {
                let f = match self.call_fn_union(f, args, span) {
                    Ok(h) => return h,
                    Err(f) => f,
                };
                let tn = self.cx.display(f.ty);
                self.cx.err(
                    format!("this expression is not callable (it has type `{tn}`)"),
                    f.span,
                );
                self.check_args_loose(args);
                return self.error_expr(span);
            }
        };
        // `const f = (x, y = 1) => …; f(2)`: the closure's defaults fill in left-out arguments.
        let closure = match &f.kind {
            H::Local(l, _) => self.f.closure_consts.get(l).copied(),
            // A module-level `const` holding the closure, called from a function.
            H::Global(g) => match self.cx.global(*g) {
                Some(g) if !g.mutable => match g.init.as_ref().map(|i| &i.kind) {
                    Some(H::Closure(c)) => Some(*c),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        // `f(rq)` for `f: (rq: Ctx, ...args: A) => R` in a generic body: what `A` is is known
        // only per instance (`[number, number]` from a callback, #379), so arguments checked
        // here against `A` are no arguments of that instance's function. TypeScript takes only
        // a spread of an `A` there too (TS2345).
        let forwarded;
        let (args, rest) = match params.last().map(|t| self.cx.ty.kind(*t)) {
            Some(TyKind::Param(_)) if rest => match self.forwarded_rest(&params, args) {
                Some(a) => {
                    forwarded = a;
                    (&forwarded[..], false)
                }
                None => return self.unforwarded_rest(args, span),
            },
            _ => (args, rest),
        };
        let mut ps = vec![];
        for (i, ty) in params.iter().enumerate() {
            // Function values: Copy args by value, others by pointer (the callee may modify
            // them; see `ownership::mutation` for how calls through function values are checked).
            let mode = if self.cx.is_copy(*ty) {
                PassMode::Copy
            } else {
                PassMode::Borrow
            };
            let mut default = closure
                .and_then(|d| self.cx.fn_info(d).params.get(i))
                .and_then(|p| p.default.clone());
            // A rest parameter without arguments is the empty array; an optional one
            // (`(a?: number) => R`) is `undefined`.
            if rest && i + 1 == params.len() {
                default = Some(self.mk(H::ArrayLit(vec![]), *ty, span));
            } else if default.is_none()
                && matches!(self.cx.ty.kind(*ty), TyKind::Option(_, n) if n.has_undefined())
            {
                default = Some(self.mk(H::Lit(hir::Lit::Null), *ty, span));
            } else if default.is_none() && i >= args.len() && self.cx.dynamic(*ty).is_some() {
                // A left-out argument of a dynamic type is `undefined`, as for a function whose
                // value the context typed without its `?` (`const g = d` for `d(x?: any)`).
                let undefined = hir::Nothing::Undefined;
                default = Some(self.dynamic_nothing(undefined, *ty, span));
            }
            ps.push(ParamSig {
                name: format!("arg{i}"),
                span,
                ty: *ty,
                mode,
                default,
            });
        }
        let c = Callable {
            what: "this function".into(),
            params: ps,
            ret,
            slot_names: vec![],
            bounds: vec![],
            constraints: vec![],
            js_numbers: false,
            positions: false,
            js_api: false,
            rest,
            defaults: vec![],
        };
        let noted = self.note_value_args(&f, args);
        self.guard_async_defaults = closure.is_some_and(|d| self.async_fn(d));
        let mut ck = self.check_call(&c, vec![], args, None, span);
        let kept = self.cx.fn_sites.value_args.len() - noted;
        self.cx.fn_sites.value_args.truncate(kept);
        if throws != self.cx.ty.never {
            self.throw_src(crate::defs::ThrowSrc::Direct(throws, span));
        }
        // Through a function type written without `throws` in a user module, it may throw what
        // is stored into the type (`throws::fn_types`); a `const` holding a closure throws what
        // that closure throws (a wrapper's hidden local too, `callback::wrap`).
        // (An async one's errors are its promise's: the call itself throws nothing more.)
        let sync = closure.filter(|c| {
            let f = self.cx.fn_info(*c);
            !f.is_async && !f.is_generator
        });
        // A wrapper's hidden local holding a named function (`FnCx::fn_consts`): the call is a
        // call of that function, whose own errors are known.
        let named = match &f.kind {
            H::Local(l, _) => self.f.fn_consts.get(l).cloned(),
            _ => None,
        };
        let named = named.filter(|(d, _)| {
            let f = self.cx.fn_info(*d);
            !f.is_async && !f.is_generator
        });
        if let Some(c) = sync {
            self.throw_src(crate::defs::ThrowSrc::Call(c, vec![], span));
        } else if let Some((d, args)) = named {
            self.throw_src(crate::defs::ThrowSrc::Call(d, args, span));
        } else if !self.cx.scopes[self.module].is_std && !self.std_fn_value(&f) {
            let site = self.site_of_value(&f);
            self.cx.note_value_call(span, f.ty, site);
            self.throw_src(crate::defs::ThrowSrc::Indirect(f.ty, site, span));
        }
        let mut f = f;
        set_place_mode(&mut f, UseMode::Borrow);
        let guard = ck.guard.take();
        let kind = H::Call {
            callee: Callee::Indirect(Box::new(f)),
            args: ck.args,
        };
        let call = self.mk(kind, ck.ret, span);
        self.guarded_call(call, guard)
    }

    #[allow(clippy::too_many_arguments)] // mirrors `obj.prop<T>(args)` plus the checking context
    pub(in crate::body) fn member_call(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        optional: bool,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.namespace_call(object, prop, type_args, args, exp, span) {
            return h;
        }
        if self.reject_argv_mutation_call(object, prop) {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        if let Some(h) = self.process_write_call(object, prop, args, exp, span) {
            return h;
        }
        if let Some(h) = self.array_fill_new(object, prop, args, exp, span) {
            return h;
        }
        if !optional {
            if let Some(h) = self.joined_literal(object, prop, args, span) {
                return h;
            }
        }
        if prop.name == "concat" && !optional {
            if let Some(h) = self.concat_as_plus(object, args, exp, span) {
                return h;
            }
        }
        if optional {
            return self.chain_with(exp, object, span, |s, recv| {
                if s.record_internal_call(&recv, prop) {
                    s.check_args_loose(args);
                    return s.error_expr(span);
                }
                s.exempt_cast_receiver(object, &recv);
                let call = s.method_call_on(recv, prop, type_args, args, None, span);
                s.clear_cast_receiver();
                call
            });
        }
        // `t.m(…)` on a narrowed `unknown`: the member read from the value held, called.
        if let Some(f) = self.narrowed_dynamic_member(object, prop, Want::Borrow, span) {
            return self.call_value(f, args, span);
        }
        let recv = match &object.kind {
            ast::ExprKind::Super => return self.super_method_call(prop, args, exp, span),
            _ => {
                // A narrowed union that may hold a view stays the union (`union_view`).
                self.view_receiver = super::member::is_name(object);
                let shared = self.shared_method_object(object, &prop.name);
                let recv = shared.unwrap_or_else(|| self.member_receiver(object, prop, true));
                self.view_receiver = false;
                recv
            }
        };
        let recv = self.record_present_member(recv, &prop.name);
        let recv = self.rest_receiver(recv, &prop.name);
        if prop.name == "concat" {
            self.note_concat(recv.ty);
        }
        if self.record_internal_call(&recv, prop) {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        let recv = match self.optional_fn_member_call(object, recv, prop, args, span) {
            Ok(call) => return call,
            Err(recv) => recv,
        };
        let recv = self.nullable_helper_receiver(recv, &prop.name);
        let r = self.in_place_receiver(object, recv);
        self.exempt_cast_receiver(object, &r.recv);
        let recv_ty = r.recv.ty;
        let call = self.method_call_on(r.recv, prop, type_args, args, exp, span);
        self.clear_cast_receiver();
        // A method writing a frozen array tests its mark first (`frozen_array.rs`).
        let call = self.frozen_array_call(object, recv_ty, prop, args, call, span);
        self.after_receiver(r.before, call)
    }
}
