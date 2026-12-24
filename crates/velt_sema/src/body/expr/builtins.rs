//! Builtins: `console.log/info/debug/error/warn`, `process.exit`, `process.memoryUsage`, `panic`, `shared`, `Ok`/`Err`, enum variant
//! constructors, the builtin array/`clone` methods, the M3 task builtins (`spawn`, `sleep`,
//! `yieldNow`, `Promise.all/race/allSettled/any`, `performance.now`, `Date.now`; see `tasks.rs`).
//! The intrinsics std declares (std/lang/intrinsics) are called like functions: `intrinsics.rs`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use super::intrinsics::param;
use super::method::BuiltinMethod;
use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, PassMode, TyId, TyKind};

/// The prelude's function a program's own `process.exit` calls (std/prelude/process.velt).
const PROCESS_EXIT: &str = "processExit";

impl FnCx<'_, '_> {
    /// Call of a builtin function name (not shadowed by a local or item).
    pub(crate) fn builtin_call(
        &mut self,
        id: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        // `globalThis.X(…)` where a local `X` hides the global (`global_this::GLOBAL_READ`).
        let name = crate::global_this::global_spelling(&id.name);
        match name {
            super::overload_arg::OVERLOAD_ARG => self.overload_arg(type_args, args, span),
            "panic" => self.simple_intrinsic(Intrinsic::Panic, "`panic`", args, exp, span),
            "shared" => {
                // `shared<i64>(0)`: the written type argument types the value. Without one, an
                // integer literal is an `i64` (`shared(0)` is an atomic counter).
                let exp = match (type_args, args) {
                    ([t], _) => {
                        let t = self.resolve(t);
                        Some(self.cx.ty.intern(TyKind::Shared(t)))
                    }
                    ([], [a]) if exp.is_none() && super::member::untyped_int(a) => {
                        Some(self.cx.ty.intern(TyKind::Shared(self.cx.ty.i64)))
                    }
                    // Where a `shared<T> | null` is expected, the value is a `shared<T>`.
                    _ => exp.map(|t| match self.cx.ty.kind(t) {
                        TyKind::Option(inner, _)
                            if matches!(self.cx.ty.kind(*inner), TyKind::Shared(_)) =>
                        {
                            *inner
                        }
                        _ => t,
                    }),
                };
                let e = self.simple_intrinsic(Intrinsic::SharedNew, "`shared`", args, exp, span);
                if let H::Call { args: a, .. } = &e.kind {
                    if let [x] = a.as_slice() {
                        let (t, at) = (x.ty, x.span);
                        self.no_generator_copy(t, crate::body::GenCopy::Shared, at);
                    }
                }
                e
            }
            "Boolean" => self.boolean_call(args, span),
            "spawn" => self.spawn_call(args, exp, span),
            "attempt" => self.attempt_call(args, span),
            "sleep" => self.simple_intrinsic(Intrinsic::Sleep, "`sleep`", args, exp, span),
            "yieldNow" => self.simple_intrinsic(Intrinsic::YieldNow, "`yieldNow`", args, exp, span),
            _ => {
                // Calling another environment's global (`requestAnimationFrame(cb)`) throws
                // Node's `ReferenceError` before the arguments are evaluated.
                if let Some(h) = self.browser_global_read(id) {
                    self.check_args_loose(args);
                    return h;
                }
                if !self.early_reads.contains(&id.span)
                    && !self.hidden_global_unsupported(id)
                    && !self.unknown_namespace_member(name, id.span)
                    && !self.fn_expr_self_ref(name, id.span)
                {
                    let msg = format!("cannot find `{name}` in this scope");
                    self.cx.not_found(msg, name, id.span);
                }
                self.check_args_loose(args);
                self.error_expr(span)
            }
        }
    }

    pub(super) fn simple_intrinsic(
        &mut self,
        i: Intrinsic,
        what: &str,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let mut c = self.intrinsic_sig(i, span);
        c.what = what.to_string();
        let slots = vec![None; c.slot_names.len()];
        let ck = self.check_call(&c, slots, args, exp, span);
        self.intrinsic(i, ck.args, ck.ret, span)
    }

    /// The error type of the promises of `args`, one array literal of promises with no spread
    /// (`never` when none rejects), each a promise of `value`; `None` for anything else, left to
    /// inference.
    fn literal_promise_errors(
        &mut self,
        args: &[ast::Expr],
        value: Option<TyId>,
        span: Span,
    ) -> Option<TyId> {
        let [ast::Expr {
            kind: ast::ExprKind::Array(items),
            ..
        }] = args
        else {
            return None;
        };
        let never = self.cx.ty.never;
        let mut errors = vec![];
        for e in items {
            if matches!(e.kind, ast::ExprKind::Spread(_)) {
                return None;
            }
            // One without a type of its own (`Promise.resolve(null)`) takes the value's.
            let p = self.trial_type(e).or_else(|| {
                let exp = self.cx.ty.promise(value?);
                self.trial_with(|lw| lw.expr(e, Some(exp), Want::Move).ty)
            })?;
            let e = self.cx.ty.promise_error(p)?;
            if e != never && !errors.contains(&e) {
                errors.push(e);
            }
        }
        Some(match errors.as_slice() {
            [] => never,
            [e] => *e,
            _ => self.cx.union_of(&errors, false, span),
        })
    }

    /// `Promise.all<T>(ps)` / `Promise.race<T>(ps)` (or `<T, E>`) with `T` written, where `T` was
    /// left to be inferred and lost: each promise is checked as a `Promise<T>`. One that would be
    /// converted to it through a `then` (a `Promise<Dog>` in `Promise.all<Named>([…])` with an
    /// interface) is refused: such a promise settles a step after its own (#4011 item 1), so
    /// another promise could settle or reject first where Node has this one first
    /// (`refuse_converted`).
    pub(super) fn promise_combinator_typed(
        &mut self,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let (i, what) = match prop.name.as_str() {
            "all" => (Intrinsic::PromiseAll, "`Promise.all`"),
            _ => (Intrinsic::PromiseRace, "`Promise.race`"),
        };
        let mut c = self.intrinsic_sig(i, span);
        c.what = what.to_string();
        let mut slots = vec![None; c.slot_names.len()];
        for (slot, t) in slots.iter_mut().zip(type_args) {
            *slot = Some(self.resolve(t));
        }
        // `E` left out: the error type of the promises of an array literal, so that its elements
        // are checked as promises of one type (else they are an array of a union of them).
        if slots[1].is_none() {
            slots[1] = self.literal_promise_errors(args, slots[0], span);
        }
        if let Some(t) = slots[0] {
            let e = slots[1].unwrap_or(self.cx.ty.never);
            if self.refuse_converted(what, args, t, e) {
                return self.error_expr(span);
            }
        }
        let ck = self.check_call(&c, slots, args, exp, span);
        self.intrinsic(i, ck.args, ck.ret, span)
    }

    /// Reports each promise of the array literal `args` that is no `Promise<t>` and would be
    /// converted to one (`promise_combinator_typed`); whether there was one. The elements are
    /// checked then, each as a promise of `t`.
    fn refuse_converted(&mut self, what: &str, args: &[ast::Expr], t: TyId, e: TyId) -> bool {
        let [ast::Expr {
            kind: ast::ExprKind::Array(items),
            ..
        }] = args
        else {
            return false;
        };
        let pt = self.cx.ty.promise_rejecting(t, e);
        let mut refused = false;
        for item in items {
            let Some(p) = self.trial_with(|lw| lw.expr(item, Some(pt), Want::Move).ty) else {
                continue;
            };
            let Some(v) = self.cx.ty.promise_payload(p) else {
                continue;
            };
            let on_time = crate::collect::covariant::settles_as(self.cx, v, t);
            if v == t || on_time || self.cx.ty.is_bottom(v) {
                continue;
            }
            let (shown, want) = (self.cx.display(p), self.cx.display(pt));
            self.cx.error(
                Diagnostic::error(
                    format!("{what} with its type argument would convert this `{shown}` to a `{want}`, which is not supported yet"),
                    item.span,
                )
                .with_note("a converted promise settles a step after its own, so another promise could settle or reject first where Node has this one first (#4011)")
                .with_note("make the promise with that type (`async function f(): Promise<A | B>`), or leave out the type argument when the promises have one type"),
            );
            refused = true;
        }
        if refused {
            for item in items {
                self.expr(item, Some(pt), Want::Move);
            }
        }
        refused
    }

    /// The prelude's [`PROCESS_EXIT`] when this code is a program's own (not std's) and the
    /// prelude has it.
    fn exit_through_prelude(&self) -> Option<DefId> {
        match self.cx.prelude.get(PROCESS_EXIT) {
            Some(Item::Def(d)) if !self.cx.scopes[self.module].is_std => Some(*d),
            _ => None,
        }
    }

    /// `process.exit(args)` as a call of the prelude's `d`. The argument is checked as the
    /// intrinsic's is, an `i32`: not by the rule for a program's calls of std's functions, which
    /// would let a `number` in and truncate it.
    fn prelude_exit(
        &mut self,
        d: DefId,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let mut c = self.fn_callable(d, "`process.exit`".to_string(), span);
        c.js_numbers = false;
        let slots = vec![None; c.slot_names.len()];
        let ck = self.check_call(&c, slots, args, exp, span);
        let kind = H::Call {
            callee: hir::Callee::Def(d, ck.type_args),
            args: ck.args,
        };
        self.mk(kind, ck.ret, span)
    }

    /// `console.log(...)`, `console.error(...)`, `process.exit(code)`, `process.memoryUsage()`,
    /// `Promise.all(ps)` (and `race`, `allSettled`, `any`),
    /// `performance.now()`, `Date.now()`.
    pub(crate) fn namespace_builtin(
        &mut self,
        ns: &ast::Ident,
        prop: &ast::Ident,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        // `Promise.all([a, b])` of different value types: a tuple (`promise_tuple`).
        if crate::global_this::global_spelling(&ns.name) == "Promise"
            && matches!(prop.name.as_str(), "all" | "allSettled" | "race" | "any")
        {
            if let Some(h) = self.promise_all_tuple(&prop.name, args, exp, span) {
                return Some(h);
            }
            if let Some(h) = self.promise_all_of_tuple(&prop.name, args, exp, span) {
                return Some(h);
            }
            if let Some(h) = self.promise_all_values(&prop.name, args, exp, span) {
                return Some(h);
            }
        }
        // `Promise.all(ps)` and the others take any iterable, as in TypeScript: a `Map`'s or a
        // `Set`'s iterator (or a generator) is collected into the array they take. (Set after the forms
        // above looked at the argument, whose check would take it.)
        if crate::global_this::global_spelling(&ns.name) == "Promise"
            && matches!(prop.name.as_str(), "all" | "race" | "allSettled" | "any")
        {
            self.collect_iterable_args = true;
        }
        let simple = match (
            crate::global_this::global_spelling(&ns.name),
            prop.name.as_str(),
        ) {
            // A program's own exit goes through the prelude, which tells the leak counters'
            // report that live frames keep what they hold (std/prelude/process.velt
            // `processExit`); std's exits, and a program without that prelude, are the intrinsic.
            ("process", "exit") => match self.exit_through_prelude() {
                Some(d) => return Some(self.prelude_exit(d, args, exp, span)),
                None => Some((Intrinsic::Exit, "`process.exit`")),
            },
            ("Promise", "all") => Some((Intrinsic::PromiseAll, "`Promise.all`")),
            ("Promise", "race") => Some((Intrinsic::PromiseRace, "`Promise.race`")),
            ("Promise", "allSettled") => {
                return Some(self.prelude_call(
                    "promiseAllSettled",
                    "Promise.allSettled",
                    &[],
                    args,
                    exp,
                    span,
                ));
            }
            ("process", "memoryUsage") => {
                let what = "process.memoryUsage";
                return Some(self.prelude_call("processMemoryUsage", what, &[], args, exp, span));
            }
            ("Promise", "any") => {
                return Some(self.prelude_call("promiseAny", "Promise.any", &[], args, exp, span));
            }
            ("performance", "now") => Some((Intrinsic::PerfNow, "`performance.now`")),
            ("Date", "now") => Some((Intrinsic::DateNow, "`Date.now`")),
            _ => None,
        };
        if let Some((i, what)) = simple {
            return Some(self.simple_intrinsic(i, what, args, exp, span));
        }
        if (
            crate::global_this::global_spelling(&ns.name),
            prop.name.as_str(),
        ) == ("Array", "from")
        {
            return Some(self.array_from(args, exp, span));
        }
        // `Array.of(a, b)` is `[a, b]`, also of one number.
        if (
            crate::global_this::global_spelling(&ns.name),
            prop.name.as_str(),
        ) == ("Array", "of")
        {
            let list = super::setters::synth(ast::ExprKind::Array(args.to_vec()), span);
            return Some(self.expr(&list, exp, Want::Move));
        }
        let intr = match (
            crate::global_this::global_spelling(&ns.name),
            prop.name.as_str(),
        ) {
            // Node writes `log`, `info` and `debug` to stdout, `error` and `warn` to stderr.
            ("console", "log" | "info" | "debug") => Intrinsic::Print,
            ("console", "error" | "warn") => Intrinsic::PrintErr,
            (n @ ("console" | "process" | "Promise" | "performance" | "Date"), p) => {
                self.cx
                    .err(format!("no function `{p}` in `{n}`"), prop.span);
                self.check_args_loose(args);
                return Some(self.error_expr(span));
            }
            _ => return None,
        };
        Some(self.print(intr, args, span))
    }

    fn print(&mut self, intr: Intrinsic, args: &[ast::Expr], span: Span) -> hir::Expr {
        // A first string followed by more arguments may hold format specifiers (#3662).
        let mut out = vec![];
        let mut rest = args;
        if let [first, more @ ..] = args {
            if !more.is_empty() {
                let h = self.printed_expr(first);
                match self.console_format(intr, first, h, more, span) {
                    Ok(done) => return done,
                    Err(printed) => out.push(printed),
                }
                rest = more;
            }
        }
        for a in rest {
            let h = self.printed_expr(a);
            out.push(self.print_value(a, h));
        }
        self.intrinsic(intr, out, self.cx.ty.unit, span)
    }

    /// The printed argument `a`, checked as `h` (`printed_expr`), as `console.log` prints it.
    pub(super) fn print_value(&mut self, a: &ast::Expr, h: hir::Expr) -> hir::Expr {
        self.print_value_with(a, h, true)
    }

    /// [`Self::print_value`]; `inspect_hook`: a class's own `[INSPECT]()` is called here (else
    /// the lowering's inspect calls it, as for a value inside a container: `%o`, `%O`).
    pub(super) fn print_value_with(
        &mut self,
        _a: &ast::Expr,
        h: hir::Expr,
        inspect_hook: bool,
    ) -> hir::Expr {
        let h = self.read_shared(h);
        // A `Date` prints as its ISO string, like Node.
        let h = match inspect_hook {
            true => self.own_to_string(h, crate::hooks::INSPECT),
            false => h,
        };
        let h = self.narrowed_for_print(h);
        // A literal with accessors prints as Node shows it (`[Getter]`), through `any`.
        let h = self.literal_iface_as_any(h);
        // An interface value prints as the object it holds (`object_text`).
        let h = self.printed_iface_as_any(h);
        // A `void` variable (`then((v) => console.log(v))` on a `Promise<void>`) holds
        // `undefined`. A call returning nothing stays an error: Velt's `reverse()` returns
        // nothing where TypeScript's returns the array.
        let h = match h.ty == self.cx.ty.unit && matches!(h.kind, hir::ExprKind::Local(..)) {
            true => {
                let at = h.span;
                let undefined = super::setters::synth(ast::ExprKind::Lit(ast::Lit::Undefined), at);
                let u = self.expr(&undefined, None, Want::Move);
                let ty = u.ty;
                let block = hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: hir::StmtKind::Expr(h),
                        span: at,
                    }],
                    value: Some(Box::new(u)),
                    span: at,
                };
                self.mk(hir::ExprKind::Block(block), ty, at)
            }
            false => h,
        };
        if !self.printable(h.ty) {
            let tn = self.cx.display(h.ty);
            let mut d = Diagnostic::error(format!("cannot print a value of type `{tn}`"), h.span);
            if matches!(self.cx.ty.kind(h.ty), TyKind::Simd(_)) {
                d = d.with_note("print its lanes (`v.lane(0)`), or a mask's `bitmask()`");
            }
            self.cx.error(d);
        }
        h
    }

    /// `Enum.Variant` / `Enum.Variant(args)`.
    pub(crate) fn variant_value(
        &mut self,
        d: DefId,
        prop: &ast::Ident,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let e = self.cx.enum_info(d).expect("ICE: enum");
        let ename = e.name.clone();
        let Some(vi) = e.variants.iter().position(|v| v.name == prop.name) else {
            self.cx.err(
                format!("no variant `{}` in enum `{ename}`", prop.name),
                prop.span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        let (payload, names, n) = (
            e.variants[vi].payload.clone(),
            e.generics.names.clone(),
            e.generics.len(),
        );
        self.cx
            .rec_ref(prop.span, crate::ide::record::Target::Variant(d, vi as u32));
        let params = payload
            .iter()
            .map(|t| param(*t, PassMode::Owned, span))
            .collect();
        let args_ty: Vec<TyId> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let ret = self.cx.ty.intern(TyKind::Adt(d, args_ty));
        let c = Callable {
            what: format!("variant `{ename}.{}`", prop.name),
            params,
            ret,
            slot_names: names,
            bounds: vec![vec![]; n],
            constraints: vec![],
            js_numbers: false,
            positions: false,
            js_api: false,
            rest: false,
            defaults: vec![],
        };
        let ck = self.check_call(&c, vec![None; n], args, self.hint(exp), span);
        let kind = H::Variant {
            def: d,
            type_args: ck.type_args,
            variant: vi as u32,
            args: ck.args,
        };
        self.mk(kind, ck.ret, span)
    }

    pub(crate) fn builtin_method_call(
        &mut self,
        mut recv: hir::Expr,
        b: BuiltinMethod,
        prop: &ast::Ident,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let many = args.len() != 1
            || args
                .iter()
                .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)));
        if b == BuiltinMethod::Push && many && self.cx.ty.array_elem(recv.ty).is_some() {
            return self.push_items(recv, args, exp, span);
        }
        if b == BuiltinMethod::ToString && !args.is_empty() && self.cx.ty.is_numeric(recv.ty) {
            return self.number_to_string_radix(recv, args, exp, span);
        }
        let (i, name) = match b {
            BuiltinMethod::Push => (Intrinsic::ArrayPush, "push"),
            BuiltinMethod::Pop => (Intrinsic::ArrayPop, "pop"),
            BuiltinMethod::Clone => (Intrinsic::Clone, "clone"),
            BuiltinMethod::ToString => (Intrinsic::ToString, "toString"),
            BuiltinMethod::SharedAdd => (Intrinsic::SharedAdd, "add"),
            BuiltinMethod::SharedGet => (Intrinsic::SharedGet, "get"),
            BuiltinMethod::SharedSet => (Intrinsic::SharedSet, "set"),
            BuiltinMethod::MutexWith => return self.mutex_with(recv, args, span, false),
            BuiltinMethod::LockRead => return self.mutex_with(recv, args, span, true),
        };
        let mut c = self.intrinsic_sig(i, span);
        c.what = format!("method `{name}`");
        let recv_param = c.params.remove(0);
        let mut slots = vec![None; c.slot_names.len()];
        self.cx.match_ty(recv_param.ty, recv.ty, &mut slots);
        // `never` binds no parameter (`match_ty`), but the elements of a `never[]` (`[].pop()`) are.
        let never = self.cx.ty.never;
        if self.cx.ty.array_elem(recv.ty) == Some(never) {
            slots.iter_mut().for_each(|s| *s = s.or(Some(never)));
        }
        // A promise pushed to an array of a `Promise<T>` written without an error type is
        // stored into that site (`throws::promise_sites`).
        let pushed = self.stored_arg_site(&recv, name, args);
        let outer = std::mem::replace(&mut self.cx.fn_sites.push, pushed);
        self.f32_receiver = self.f32_places(&recv);
        let ck = self.check_call(&c, slots, args, exp, span);
        self.cx.fn_sites.push = outer;
        match recv_param.mode {
            PassMode::BorrowMut => self.use_mutably(&mut recv, "call a mutating method on"),
            _ => {
                let m = self.use_mode(recv.ty, Want::Borrow);
                crate::body::places::set_place_mode(&mut recv, m);
            }
        }
        if i == Intrinsic::Clone
            && (self.cx.holds_generator(recv.ty) || self.cx.holds_weak(recv.ty))
        {
            let t = recv.ty;
            self.no_generator_copy(t, crate::body::GenCopy::Clone, prop.span);
        } else if i == Intrinsic::Clone && self.cx.owns_uncopyable(recv.ty) {
            let why = self.cx.uncopyable_why(recv.ty);
            let part = self.cx.uncopyable_part(recv.ty).unwrap_or(recv.ty);
            let note = format!(
                "a copy would share the resource and release it twice; give `{}` a `clone()` method that duplicates the resource (a deep copy then calls it)",
                self.cx.display(part)
            );
            self.cx.error(
                Diagnostic::error(
                    format!("{why}, so it has no automatic `clone()`"),
                    prop.span,
                )
                .with_note(note),
            );
        }
        let mut all = vec![recv];
        all.extend(ck.args);
        // The new length, where it is used: a dropped one is no code at all.
        let ret = match i == Intrinsic::ArrayPush && !self.push_dropped(exp, span) {
            true => self.cx.ty.usize,
            false => ck.ret,
        };
        self.intrinsic(i, all, ret, span)
    }
    /// `n.toString(radix)` on a number: a call of std's hook `f64ToString`, `i64ToString`
    /// or `u64ToString` (by the receiver's type), with the receiver converted to its parameter.
    fn number_to_string_radix(
        &mut self,
        recv: hir::Expr,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        use velt_common::std_hooks::{hook_index as ix, HOOKS};
        let (hook, to) = match self.cx.ty.kind(recv.ty) {
            TyKind::Int(i) if i.is_signed() => (ix::i64_to_string, self.cx.ty.i64),
            TyKind::Int(_) => (ix::u64_to_string, self.cx.ty.u64),
            _ => (ix::f64_to_string, self.cx.ty.f64),
        };
        // std without the hook is an ICE (reported by `hook_fn`).
        let Some(d) = self.cx.hook_fn(&HOOKS[hook], span) else {
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        let mut c = self.fn_callable(d, "method `toString`".into(), span);
        c.params.remove(0);
        let slots = vec![None; c.slot_names.len()];
        let ck = self.check_call(&c, slots, args, exp, span);
        let recv_span = recv.span;
        let recv = if recv.ty == to {
            recv
        } else {
            self.mk(H::Cast(Box::new(recv)), to, recv_span)
        };
        let mut call_args = vec![recv];
        call_args.extend(ck.args);
        self.mk(
            H::Call {
                callee: hir::Callee::Def(d, vec![]),
                args: call_args,
            },
            self.cx.ty.str_,
            span,
        )
    }
}
