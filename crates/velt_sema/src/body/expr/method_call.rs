//! Building method calls on a checked receiver: direct (`Callee::Def`), virtual, interface
//! (`Dyn` / `ParamMethod`) and builtin; the receiver is converted to the declaring type and
//! used per the method's `this` mode.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::iface_call::IfaceSlot;
use super::method::Resolved;
use super::setters::synth;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::hir::{self, Callee, DefId, ExprKind as H, PassMode, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// Method call on a checked receiver.
    pub(crate) fn method_call_on(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let recv = match self.is_string_enum(recv.ty) {
            true => self.widen_literal_receiver(recv, &prop.name),
            false => recv,
        };
        let recv = match self.dynamic_method_call(recv, prop, args, span) {
            Ok(h) => return h,
            Err(recv) => recv,
        };
        // A `Record` method the compiler calls (std's symbols name it): a proxy's traps' errors.
        if prop.name.starts_with('\u{FFFF}') {
            self.record_trap_src(recv.ty, &prop.name, span);
        }
        // `xs.reduce(f)` without an initial value: TypeScript's other overload, std's
        // `[ARRAY_REDUCE_FIRST]` (array_nested.velt), and the same for `reduceRight`.
        let first = match prop.name.as_str() {
            "reduce" => Some(velt_common::std_key!(array_reduce_first)),
            "reduceRight" => Some(velt_common::std_key!(array_reduce_right_first)),
            _ => None,
        };
        if let Some(first) = first.filter(|_| {
            args.len() == 1 && type_args.is_empty() && self.cx.ty.array_elem(recv.ty).is_some()
        }) {
            let first = ast::Ident {
                name: first.to_string(),
                span: prop.span,
            };
            return self.method_call_on(recv, &first, type_args, args, exp, span);
        }
        let recv = match self.tuple_array_call(recv, prop, (type_args, args), exp, span) {
            Ok(h) => return h,
            Err(recv) => recv,
        };
        let recv = match self.brand_tag_call(recv, prop, args, span) {
            Ok(h) => return h,
            Err(recv) => recv,
        };
        let recv = match self.record_view_call(recv, prop, args, span) {
            Ok(h) => return h,
            Err(recv) => recv,
        };
        // A branded value has its primitive's (or its class's) methods.
        let recv = self.unbrand(recv);
        // `x.valueOf()` of a primitive is the value itself, as in JS (#4025).
        if prop.name == "valueOf" && args.is_empty() && self.primitive_value(recv.ty) {
            return self.share_if_place(recv);
        }
        // `b.toString(radix)` of a bigint: its `toStringRadix`, which throws JS's RangeError
        // for a radix outside 2 to 36 (and takes `undefined` as 10). `toString()` itself is the
        // hook `String(b)` calls, which can't throw (`hooks::check_throws`), and a literal radix
        // of 2 to 36 calls it directly, so code that can't throw (a sort comparator, another
        // `toString`) can write `b.toString(16)`. A machine-integer radix (velt/math's own
        // `toString(radix: i64)`) is `toStringRadixInt`'s. Not in std, where they call it.
        let std = self.cx.scopes[self.module].is_std;
        let checked = args.len() == 1 && !std && !radix_literal(&args[0]);
        if prop.name == "toString" && checked && type_args.is_empty() {
            let t = self.cx.widened(recv.ty);
            if self.is_bigint(t) {
                let int = self
                    .trial_type(&args[0])
                    .is_some_and(|r| self.cx.ty.is_int(r));
                let name = if int {
                    "toStringRadixInt"
                } else {
                    "toStringRadix"
                };
                let radix = ast::Ident {
                    name: name.to_string(),
                    span: prop.span,
                };
                return self.method_call_on(recv, &radix, type_args, args, exp, span);
            }
        }
        if prop.name == "revive"
            && matches!(self.cx.ty.kind(recv.ty), TyKind::Adt(d, _) if self.cx.is_json_value(*d))
            && args
                .first()
                .and_then(|a| self.json_callback_typed(a, "`JsonValue.revive`", false))
                == Some(false)
        {
            return self.error_expr(span);
        }
        // A `shared<T>` has `T`'s methods (#36): they read the value inside, and one that
        // modifies its receiver is an error (`frozen_write`).
        let recv = match matches!(self.cx.ty.kind(recv.ty), TyKind::Shared(_))
            && !self.method_exists(recv.ty, &prop.name)
        {
            true => self.frozen_view(recv, Some(&prop.name)),
            false => recv,
        };
        if self.cx.frozen_reads && self.frozen_buffer_view(&recv, &prop.name, span) {
            for a in args {
                self.expr(a, None, Want::Borrow);
            }
            return self.error_expr(span);
        }
        // `x.toFixed(2)`: a number's method (`literal_locals`).
        self.literal_use_number(&recv);
        // `s.replace(/a/g, "b")`: std/regex's method for a regex argument (`regex_args`).
        if recv.ty == self.cx.ty.str_ {
            // `s.replace(p, …)` with a `p` that may be a string or a `RegExp` at run time.
            if self.any_pattern(prop, args) {
                return self.any_pattern_call(recv, prop, args, span);
            }
            // `s.replace("a", (m, offset) => …)`: a function as the replacement of a string
            // pattern is std's hook too, called with the same arguments.
            let regex = self.regex_string_call(prop, args);
            let call = regex.or_else(|| {
                let hook = self.string_replacer_call(prop, args)?;
                Some((hook, args.to_vec()))
            });
            if let Some((hook, args)) = call {
                return self.with_temp("<string>", recv, span, span, |lw, s| {
                    let call = ast::ExprKind::Call {
                        callee: Box::new(synth(
                            ast::ExprKind::Ident(ast::Ident {
                                name: hook.into(),
                                span: prop.span,
                            }),
                            prop.span,
                        )),
                        type_args: type_args.to_vec(),
                        args: std::iter::once(s.clone()).chain(args).collect(),
                        optional: false,
                    };
                    lw.expr(&synth(call, span), exp, Want::Move)
                });
            }
        }
        self.method_call_at(recv, prop, type_args, args, exp, span, false)
    }

    /// Method call on a checked receiver; `getter` for a property read of a `get` accessor.
    #[allow(clippy::too_many_arguments)] // `method_call_on` plus how the member is used
    pub(crate) fn method_call_at(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
        getter: bool,
    ) -> hir::Expr {
        if self.cx.ty.is_bottom(recv.ty) {
            // A receiver narrowed to `never` panics before the call: the call is unreachable.
            let never = recv.ty == self.cx.ty.never;
            match never {
                true => self.check_args_unreached(args),
                false => self.check_args_loose(args),
            }
            return if never { recv } else { self.error_expr(span) };
        }
        if self.shadowed_private_name(recv.ty, prop) {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        // A field holding an overloaded function's value (`overload_sets`).
        let recv = match self.overload_set_field_call(recv, prop, type_args, args, exp, span) {
            Ok(h) => return h,
            Err(recv) => recv,
        };
        // A comparator of `any` values may throw from what it reads: std/prelude/sort.velt.
        let dynamic_sort = self.dynamic_sort_name(recv.ty, prop, args);
        // The method as written, for the read-only check (`sort` is renamed just below).
        let written = prop;
        let prop = dynamic_sort.as_ref().unwrap_or(prop);
        // Methods of a literal type are its base type's (`kind.toUpperCase()`).
        let recv = self.widen_literal_receiver(recv, &prop.name);
        let recv = self.without_trap_vars(recv);
        // A search or key method of an `f16`/`bf16` collection with a `number` (#2049).
        let recv = match getter {
            true => recv,
            false => match self.storage_search(recv, prop, type_args, args, exp, span) {
                Ok(h) => return h,
                Err(recv) => recv,
            },
        };
        // A search through elements that hold an overload set compares them by identity.
        if !getter && self.reject_set_search(recv.ty, &prop.name, prop.span) {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        // `routes.includes(s as Route)` of a `string` `s` compares the string (#1410).
        let recv = match getter {
            true => recv,
            false => match self.literal_search(recv, prop, type_args, args, exp, span) {
                Ok(h) => return h,
                Err(recv) => recv,
            },
        };
        // `xs.join()` / `xs.toString()` write each element as JS's `String(x)` (js_list.rs; a
        // list of `any`, `unknown` or `object` values: any_text.rs).
        let list_text = match prop.name.as_str() {
            "join" => args.len() <= 1,
            "toString" => args.is_empty(),
            _ => false,
        };
        if list_text && !getter && self.joins_dynamic(recv.ty) {
            return self.dynamic_list_join(recv, args, span);
        }
        // A list of literals with accessors: through `any`, each element `[object Object]`.
        if list_text
            && !getter
            && matches!(self.cx.ty.kind(recv.ty), TyKind::Array(_))
            && self.holds_literal_iface(recv.ty, 0)
        {
            let recv = self.share_if_place(recv);
            let recv = self.literal_iface_as_any(recv);
            if self.cx.dynamic(recv.ty).is_some() {
                if let Ok(h) = self.dynamic_method_call(recv, prop, args, span) {
                    return h;
                }
                return self.error_expr(span);
            }
            return self.method_call_at(recv, prop, type_args, args, exp, span, getter);
        }
        let writes_list = matches!(prop.name.as_str(), "join" | "toString")
            && matches!(self.cx.ty.kind(recv.ty), TyKind::Array(_));
        if writes_list
            && (self.reject_ptr_text(&recv)
                || self.reject_js_list(recv.ty, &format!("`{}`", prop.name), prop.span))
        {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        let recv = match list_text && writes_list && !getter {
            true => match self.primitive_list_text(recv, args.first()) {
                Ok(text) => return text,
                Err(recv) => recv,
            },
            false => recv,
        };
        if writes_list {
            self.note_primitive_elements(recv.ty);
        }
        if writes_list && self.list_meets_symbol(recv.ty, 0) {
            // A symbol's `ToString` throws Node's `TypeError` (js_list.rs), which lowering throws
            // to a `catch` here that takes one, as for a call through `any` (#4376).
            self.note_any_call();
        }
        if prop.name == crate::collect::DISPOSE && !getter && !self.f.using_hook {
            return self.explicit_dispose(recv, args, span);
        }
        if !getter
            && matches!(self.cx.ty.kind(recv.ty), TyKind::Promise(..))
            && super::promise_then::is_promise_callback_method(&prop.name)
        {
            return self.promise_callback_call(recv, prop, args, span);
        }
        let recv = match self.cx.has_overloads && !getter {
            true => match self.overloaded_method_call(recv, prop, type_args, args, exp, span) {
                Ok(h) => return h,
                Err(recv) => recv,
            },
            false => recv,
        };
        self.readonly_method_call(&recv, &written.name, args, prop.span);
        // A read-only array has its array's methods; the mutating ones are refused just above
        // (#3061). The twin is the same array for lowering.
        let mut recv = recv;
        recv.ty = self.cx.ty.mutable_twin(recv.ty);
        // So has an array of read-only ones those of an array of arrays that only read it
        // (`flat()` of a `(readonly T[])[]`, #5960).
        if matches!(prop.name.as_str(), "flat" | "join") {
            if let Some(e) = self.cx.ty.array_elem(recv.ty) {
                let e = self.cx.ty.mutable_twin(e);
                recv.ty = self.cx.ty.array(e);
            }
        }
        let Some(r) = self.resolve_method(recv.ty, &prop.name) else {
            // A method of an interface every member of a union extends.
            // `xs.slice(1)` on a `number[] | string[]` (#5142).
            if let Some(h) = self.array_union_element_method(&recv, prop, span) {
                return h;
            }
            let recv = match self.array_union_view(recv, span) {
                Ok(recv) => {
                    return self.method_call_at(recv, prop, type_args, args, exp, span, getter)
                }
                Err(recv) => recv,
            };
            let recv = match self.cx.union_def(recv.ty).is_some() {
                true => match self.union_iface_receiver(recv, &prop.name) {
                    Ok(recv) => {
                        return self.method_call_at(recv, prop, type_args, args, exp, span, getter)
                    }
                    Err(recv) => match self
                        .union_member_call(recv, prop, type_args, args, exp, span, getter)
                    {
                        Ok(h) => return h,
                        Err(recv) => recv,
                    },
                },
                false => recv,
            };
            // `e.toString()` on an error union: `Error`'s method, dispatched to each class's.
            if self.is_error_union(recv.ty) {
                let recv = self.error_union_accessor(recv, &prop.name);
                if !self.is_error_union(recv.ty) {
                    return self.method_call_at(recv, prop, type_args, args, exp, span, getter);
                }
                return self.no_method(recv, prop, args, span);
            }
            if prop.name == "toString" && args.is_empty() && !getter {
                return match self.union_to_string(recv, span) {
                    Ok(h) => h,
                    Err(recv) => self.no_method(recv, prop, args, span),
                };
            }
            return self.no_method(recv, prop, args, span);
        };
        // `g.throw(e)` with `e: never` (from the `catch` of a `try` that cannot throw) cannot
        // run: the call is its argument, so it adds no `any` to what the caller throws.
        if prop.name == "throw" && args.len() == 1 && self.cx.generator_result(recv.ty).is_some() {
            let mark = crate::body::recheck::Mark::here(self.cx);
            let frames = self.trial_frames();
            let never = self.expr(&args[0], None, Want::Move).ty == self.cx.ty.never;
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
            if never {
                let arg = self.expr(&args[0], None, Want::Move);
                let block = hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: hir::StmtKind::Expr(recv),
                        span,
                    }],
                    value: Some(Box::new(arg)),
                    span,
                };
                return self.mk(H::Block(block), self.cx.ty.never, span);
            }
        }
        if prop.name == "next" && !args.is_empty() && self.cx.generator_result(recv.ty).is_some() {
            // `next(value)` on a `Generator<T, E, N>`: the prelude's `nextWith(value)`.
            let n = self.cx.generator_next_ty(recv.ty);
            if args.len() == 1 && !self.cx.ty.is_bottom(n) {
                if let Some(Resolved::Def {
                    def,
                    slots,
                    recv_ty,
                    ..
                }) = self.resolve_method(recv.ty, "nextWith")
                {
                    return self
                        .def_method_call(recv, def, slots, recv_ty, type_args, args, exp, span);
                }
            }
            self.cx.error(
                Diagnostic::error("`next()` takes no argument", args[0].span).with_note(
                    "`next(value)` makes the paused `yield` evaluate to `value`, which needs the generator's type to say what it takes: declare it `Generator<T, void, N>` (`N`: the type of the values `next` passes), or write `next()`",
                ),
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        if let Resolved::Def { def, .. } = &r {
            self.no_generator_send(recv.ty, *def, span);
        }
        self.check_extension_ambiguity(&r, &prop.name, prop.span);
        self.check_private(self.method_private_to(&r), &prop.name, prop.span);
        self.rec_method(prop.span, &r);
        if self.is_getter(&r) && !getter {
            // `o.g(args)` with `g` a getter: TypeScript reads the getter and calls what it returns
            // (#2762). A getter returning no function is an error naming the fix.
            let f = self.method_call_at(recv.clone(), prop, &[], &[], None, span, true);
            if self.callable_value(f.ty) {
                return self.call_value(f, args, span);
            }
            self.cx.error(
                Diagnostic::error(
                    format!("`{}` is a getter, not a method", prop.name),
                    prop.span,
                )
                .with_note(format!("read it as a property: `.{}`", prop.name)),
            );
        }
        match r {
            Resolved::Def {
                def,
                slots,
                recv_ty,
                is_static,
            } => {
                if is_static {
                    self.cx.err(
                        format!("`{}` is a static method; call it on the type", prop.name),
                        prop.span,
                    );
                }
                self.check_generic_override(recv.ty, prop);
                self.def_method_call(recv, def, slots, recv_ty, type_args, args, exp, span)
            }
            Resolved::Virtual { def, slot, slots } => {
                let c = self.fn_callable(def, format!("method `{}`", prop.name), span);
                // Left-out arguments take the default of the override that runs.
                let Ok((fill, args)) = self.virtual_fill(&c, recv.ty, (def, slot), args, span)
                else {
                    return self.error_expr(span);
                };
                let args = &args[..];
                let this_recv = self.this_recv(&recv);
                // Std's own general fill slot: a program's may fill more parameters.
                let general = fill.as_ref().is_some_and(|t| t.trailing.is_none());
                let (c, slot, throws_def) = match &fill {
                    Some(t) => (self.fill_callable(&c, t, span), t.slot, t.entry),
                    None => (c, slot, def),
                };
                let mark = self.undefined_args.len();
                self.guard_async_defaults = self.async_fn(def);
                let mut ck = self.check_call(&c, slots, args, exp, span);
                if fill.is_none() || general {
                    self.note_left_out((def, general), args, span, mark);
                }
                let recv = self.receiver(recv, None, self.this_mode(def), self.is_async_fn(def));
                let recv = self.hoist_receiver(recv, &mut ck.guard);
                let mut all = vec![recv];
                all.extend(ck.args);
                self.call_throws(throws_def, &ck.type_args, ck.ret, span);
                let kind = H::Call {
                    callee: Callee::Virtual { slot },
                    args: all,
                };
                let call = self.mk(kind, ck.ret, span);
                let call = self.guarded_call(call, ck.guard);
                self.this_result(call, def, this_recv)
            }
            Resolved::Iface {
                on_param,
                iface,
                iface_args,
                slot,
                method,
            } => {
                let s = IfaceSlot {
                    on_param,
                    iface,
                    iface_args,
                    slot,
                    rest: method.rest,
                    method,
                };
                self.iface_call(recv, s, type_args, args, exp, span)
            }
            Resolved::Builtin(b) => self.builtin_method_call(recv, b, prop, args, exp, span),
        }
    }

    #[allow(clippy::too_many_arguments)] // receiver + resolved target + call-site parts
    pub(super) fn def_method_call(
        &mut self,
        recv: hir::Expr,
        def: DefId,
        slots: Vec<Option<TyId>>,
        recv_ty: TyId,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let name = self
            .cx
            .fn_info(def)
            .name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_string();
        let mut c = self.fn_callable(def, format!("method `{name}`"), span);
        // A parameter that is `void` through the receiver's type arguments may be left out, as
        // in TS (`new Box<void>().put()` with `put(x: T)`); the call's own type arguments don't
        // count for that (`h<void>()` is TS2554, as for a function).
        let unit = self.cx.ty.unit;
        for p in &mut c.params {
            if self.cx.subst_known(p.ty, &slots) == unit {
                p.ty = unit;
            }
        }
        let mut slots = slots;
        let own = slots.iter().filter(|s| s.is_none()).count();
        self.explicit_type_args(&mut slots, own, type_args, (&c.defaults, &c.params), span);
        self.weak_key_args = self.weak_method(def);
        // A promise set into a `Map` (or pushed) whose type is a site (`throws::promise_sites`).
        let stored = self.stored_arg_site(&recv, &name, args);
        let outer = std::mem::replace(&mut self.cx.fn_sites.push, stored);
        let mark = self.undefined_args.len();
        self.guard_async_defaults = self.async_fn(def);
        self.f32_receiver = self.f32_places(&recv);
        let mut ck = self.check_call(&c, slots, args, exp, span);
        if self.cx.fn_info(def).this.is_some() {
            self.note_left_out((def, false), args, span, mark);
        }
        self.cx.fn_sites.push = outer;
        self.note_async_args(def, &ck.args);
        let this_recv = self.this_recv(&recv);
        let recv = self.receiver(
            recv,
            Some(recv_ty),
            self.this_mode(def),
            self.is_async_fn(def),
        );
        let recv = self.hoist_receiver(recv, &mut ck.guard);
        let mut all = vec![recv];
        all.extend(ck.args);
        if let Some(h) = self.sync_call(def, &mut all, ck.ret, span) {
            return h;
        }
        self.call_throws(def, &ck.type_args, ck.ret, span);
        let kind = H::Call {
            callee: Callee::Def(def, ck.type_args),
            args: all,
        };
        let call = self.mk(kind, ck.ret, span);
        let call = self.guarded_call(call, ck.guard);
        self.this_result(call, def, this_recv)
    }

    /// The receiver argument: upcast to the declaring type, then used per the `this` mode
    /// (`is_async`: of an async method).
    pub(super) fn receiver(
        &mut self,
        recv: hir::Expr,
        to: Option<TyId>,
        mode: PassMode,
        is_async: bool,
    ) -> hir::Expr {
        let mut recv = match to {
            Some(t) if t != recv.ty => self.coerce(recv, t),
            _ => recv,
        };
        let target = match &mut recv.kind {
            H::Upcast(inner) | H::Downcast(inner) => &mut **inner,
            _ => &mut recv,
        };
        match mode {
            PassMode::BorrowMut => self.use_mutably(target, "call a mutating method on"),
            PassMode::Owned => {
                self.force_move(target);
                // An async method's receiver (an object) is shared with the call when the place
                // is used again or cannot be moved from (a `using` variable), like an argument.
                let ty = target.ty;
                if crate::body::places::is_place(target) && self.cx.is_shared_value(ty) {
                    self.soft_move(target, is_async);
                }
            }
            PassMode::Copy | PassMode::Borrow => set_place_mode(target, UseMode::Borrow),
        }
        recv
    }

    fn no_method(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        // `it.map(f)` and the other iterator helpers (`iter_helpers.rs`).
        let recv = match self.iterator_helper_call(recv, prop, args, span) {
            Ok(call) => return call,
            Err(recv) => recv,
        };
        if let Some((_, fty)) = self.field_of(recv.ty, &prop.name) {
            if fty == self.cx.ty.error {
                // The field's own error was reported where it was declared.
                for a in args {
                    self.expr(a, None, Want::Move);
                }
                return self.error_expr(span);
            }
            // A field holding a function value, or a `Function` / `any` (issue #926): a dynamic
            // call of the value it holds.
            if self.callable_value(fty) {
                return match self.field_access(recv, prop, Want::Borrow, span) {
                    Some(f) => self.call_value(f, args, span),
                    None => self.error_expr(span),
                };
            }
        }
        // `r.f()` on a `Record<string, any>` (or of functions): a call of the entry's value,
        // as `r.f` reads it (`slots.header()` through `[key: string]: any`).
        if let Some((_, v)) = self.record_args(recv.ty) {
            let callable = matches!(self.cx.ty.kind(v), TyKind::FnPtr { .. })
                || matches!(
                    self.cx.dynamic(v),
                    Some(crate::any::Dynamic::Function | crate::any::Dynamic::Any)
                );
            if callable {
                let text = format!("{}.{}", self.callee_text(&recv), prop.name);
                let f = self.record_read(recv, super::record::RecordKey::Name(prop), span);
                // A missing entry of a record of functions: Node's `r.f is not a function`.
                let f = self.record_present(f, &format!("TypeError: {text} is not a function"));
                // A missing entry of a `Record<string, any>` reads as an `any` holding
                // `undefined`. Calling it is Node's `TypeError` (`r.f is not a function`), as a
                // call of any `any` that holds no function is: thrown to a `catch` around the
                // call in this function that takes a `TypeError`, else a panic (velt_vir
                // any_not_fn.rs).
                let f = match self.cx.dynamic(v) {
                    Some(_) if f.ty != v => self.coerce(f, v),
                    _ => f,
                };
                return self.call_value(f, args, span);
            }
        }
        // A function in an object part of `T & { … }` (`s.$set(v)`), read through its slot;
        // also a generic function value in an interface field.
        if let Some(f) = self.iface_field_of(recv.ty, &prop.name) {
            if matches!(self.cx.ty.kind(f.ty), TyKind::FnPtr { .. })
                || self.cx.generic_sig(f.ty).is_some()
            {
                return match self.field_access(recv, prop, Want::Borrow, span) {
                    Some(f) => self.call_value(f, args, span),
                    None => self.error_expr(span),
                };
            }
        }
        // `t.join(sep)` / `t.toString()` on a tuple, as on an array.
        let recv = match self.tuple_text_call(recv, prop, args, span) {
            Ok(text) => return text,
            Err(recv) => recv,
        };
        if crate::collect::exports::member_maybe_dropped(self.cx, recv.ty, &prop.name) {
            // The parser may have dropped its declaration (`Ctx::recovered`).
            for a in args {
                self.expr(a, None, Want::Move);
            }
            return self.error_expr(span);
        }
        let what = format!("the method `{}`", prop.name);
        if self.refuse_tuple_rest(recv.ty, &what, prop.span) {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        let tn = self.cx.display(recv.ty);
        let mut d = Diagnostic::error(
            format!("no method named `{}` found for type `{tn}`", prop.name),
            prop.span,
        );
        if self.cx.ty.bigint_named && tn.contains("never") {
            d = d.with_note(crate::types::BIGINT_NEVER_NOTE);
        }
        if recv.ty == self.cx.ty.str_ && prop.name == "length" {
            d = Diagnostic::error(
                "`length` is a property, not a method; write `s.length`",
                prop.span,
            );
        } else if self.unreadable_shared(recv.ty) {
            d = d.with_note(self.unreadable_shared_note(recv.ty));
        } else if let Some(note) = self.narrowing_note(recv.ty) {
            d = d.with_note(note);
        } else if let Some(note) = self.unnarrowed_note(recv.span) {
            d = d.with_note(note);
        } else if self.is_record_read(&recv) {
            d = d.with_note(format!(
                "the record's value type may be `null` or `undefined` itself (TypeScript refuses this call too): use `?.{0}(...)`, or keep the value you store: `(r[k] ??= []).{0}(...)`",
                prop.name
            ));
        } else if self.cx.ty.opt_payload(recv.ty) == Some(self.cx.ty.never) {
            // Always `null` / `undefined` (`r.toString()`, `r` holding a `void` result): `?.`
            // would call nothing, and TypeScript refuses it as well.
            let what = self.cx.ty.nothing_of(recv.ty).map_or("null", |n| n.word());
            d = d.with_note(format!("the value is always `{what}`"));
        } else if let Some(n) = self.cx.ty.nothing_of(recv.ty) {
            d = d.with_note(format!(
                "the value may be {}: use `?.{}(...)` or check `!= null` first",
                n.word(),
                prop.name
            ));
        }
        self.cx.error(d);
        self.check_args_loose(args);
        self.error_expr(span)
    }

    /// Is `h` a read of a `Record` key (`r[k]`, `r.name`: `Record[RECORD_GET]`)?
    fn is_record_read(&self, h: &hir::Expr) -> bool {
        matches!(&h.kind, H::Call { callee: hir::Callee::Def(d, _), .. }
            if self.cx.try_fn(*d).is_some_and(|f| f.name.ends_with(concat!("Record.", velt_common::std_key!(record_get)))))
    }

    /// Call a zero-argument method on a checked receiver (desugarings such as `entries()`).
    pub(crate) fn method_call_hir(
        &mut self,
        recv: hir::Expr,
        name: &str,
        span: Span,
    ) -> Option<hir::Expr> {
        let prop = ast::Ident {
            name: name.to_string(),
            span,
        };
        let h = self.method_call_on(recv, &prop, &[], &[], None, span);
        (!self.cx.ty.is_bottom(h.ty)).then_some(h)
    }
}

impl FnCx<'_, '_> {
    /// A call of `method` (`ch.send(v)` / `ch.trySend(v)` on std's `Channel<T>`) that copies
    /// `v` to the receiving task like a `spawn` argument: `T` cannot hold a generator.
    fn no_generator_send(&mut self, recv: TyId, method: DefId, span: Span) {
        // A method's def is named after its key in the method table (`Channel.send`), so only a
        // std method named `send` or `trySend` can be one of `channel_sends`, which looks for
        // std/sync/channel among all the modules: asked first at every std method call, that
        // lookup grew with the program.
        let send = self.cx.try_fn(method).is_some_and(|f| {
            self.cx.scopes[f.module].is_std
                && matches!(f.name.rsplit('.').next(), Some("send" | "trySend"))
        });
        if !send || !self.cx.channel_sends().contains(&method) {
            return;
        }
        if let TyKind::Adt(_, args) = self.cx.ty.kind(recv).clone() {
            if let [t] = args.as_slice() {
                self.no_generator_copy(*t, crate::body::GenCopy::Task, span);
            }
        }
    }
}

impl FnCx<'_, '_> {
    /// Is `def` a method of the prelude's `WeakMap` or `WeakSet` taking a key first (`set`,
    /// `get`, `has`, `delete`, `add`)?
    fn weak_method(&self, def: DefId) -> bool {
        let Some(owner) = self.cx.fn_info(def).owner else {
            return false;
        };
        let weak = ["WeakMap", "WeakSet"]
            .iter()
            .any(|n| self.cx.prelude_adt(n) == Some(owner));
        let name = self.cx.fn_info(def).name.rsplit('.').next().unwrap_or("");
        weak && matches!(name, "set" | "get" | "has" | "delete" | "add")
    }
}

impl FnCx<'_, '_> {
    /// `x.toString()` on a union (#1275): every member has it, and on each of them it gives
    /// what `String(x)` does (a class's own `toString`, a primitive's text), so it is written
    /// as `String(x)`. `Err` gives `recv` back for a type that is not such a union (an array
    /// member is written as `String(x)` writes an array only outside a union).
    fn union_to_string(&mut self, recv: hir::Expr, span: Span) -> Result<hir::Expr, hir::Expr> {
        let Some(members) = self.cx.union_members(recv.ty) else {
            return Err(recv);
        };
        let plain = members.iter().all(|&m| {
            !matches!(self.cx.ty.kind(m), TyKind::Array(_))
                && self.cx.ty.nothing_of(m).is_none()
                && self.cx.dynamic(m).is_none()
        });
        if !plain {
            return Err(recv);
        }
        let part = self.js_text(recv, "`x.toString()`");
        Ok(self.concat_parts(vec![part], span))
    }
}

impl FnCx<'_, '_> {
    /// Can a value of type `t` be called (`v(args)`)? A function value, a generic function, a
    /// callable object, or a `Function` / `any`.
    pub(super) fn callable_value(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::FnPtr { .. })
            // A C function pointer (`CFunction<F>`, #2187 step 5), called in unsafe code.
            || self.cx.c_fn_pointee(t).is_some()
            || self.cx.generic_sig(t).is_some()
            || self.cx.is_callable_object(t)
            || matches!(
                self.cx.dynamic(t),
                Some(crate::any::Dynamic::Function | crate::any::Dynamic::Any)
            )
    }
}

/** Is `e` an integer literal of 2 to 36, a radix `toString` always takes? */
fn radix_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => radix_literal(inner),
        ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => (2..=36).contains(value),
        _ => false,
    }
}
