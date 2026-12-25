//! M3 async expressions (https://veltlang.com/docs/reference/async/): `await`, and `spawn` of a promise or
//! of an async task body (`spawn(async () => { ... })`). The other task builtins (`sleep`,
//! `yieldNow`, `Promise.all`, `performance.now`, `Date.now`) are plain intrinsic calls.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::as_arrow;
use super::ternary::returned_cond;
use crate::any::Dynamic;
use crate::body::places::is_place;
use crate::body::switch::cases::source_text;
use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Item;
use crate::defs::{DefInfo, FnKind, ThrowSrc};
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, LocalId, PassMode, TyId, TyKind};
use crate::throws::ThrowCheck;

impl FnCx<'_, '_> {
    /// `await h`, `h` the checked operand (`async_defaults.rs` `await_expr`).
    pub(super) fn await_checked(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        // `await boom()`: the operand never gives a value to await (never_operand.rs).
        if h.ty == self.cx.ty.never {
            return h;
        }
        self.awaited_using_shares(&h);
        let awaited =
            self.await_union_with(h, true, span, &mut |s, read, p| s.awaiting(read, p, span));
        let h = match awaited {
            Ok(done) => return done,
            Err(h) => h,
        };
        self.await_throws(&h);
        if let Some(d @ (Dynamic::Any | Dynamic::Unknown)) = self.cx.dynamic(h.ty) {
            return self.await_dynamic(h, d, span);
        }
        let plain = self.awaits_as_value(h.ty);
        let ty = match self.cx.ty.kind(h.ty) {
            TyKind::Promise(t, _) => *t,
            TyKind::Error | TyKind::Never => self.cx.ty.error,
            _ if plain => return self.await_plain(h, span),
            _ => {
                let found = self.cx.display(h.ty);
                self.cx.error(
                    Diagnostic::error(format!("`await` needs a promise, found `{found}`"), h.span)
                        .with_note("only `Promise<T>` values (async calls, `spawn`, `sleep`, ...) can be awaited"),
                );
                self.cx.ty.error
            }
        };
        self.awaiting(h, ty, span)
    }

    /// The value of `yield a` in an async generator yielding `t`.
    pub(crate) fn yielded_awaiting(&mut self, a: &ast::Expr, t: TyId) -> hir::Expr {
        let h = self.expr(a, Some(t), Want::Move);
        let h = self.awaited_yield(h, Some(t));
        self.coerce(h, t)
    }

    /// The value `h` an async generator yields (`t`: its yield type, unless that is inferred): a
    /// promise is awaited, as in JS (its rejection is thrown at the `yield`;
    /// https://veltlang.com/docs/reference/functions/ "Async generators").
    pub(crate) fn awaited_yield(&mut self, h: hir::Expr, t: Option<TyId>) -> hir::Expr {
        let span = h.span;
        // An `any` or `unknown` may hold a promise, which JavaScript awaits too (#924).
        if let Some(d @ (Dynamic::Any | Dynamic::Unknown)) = self.cx.dynamic(h.ty) {
            return self.await_dynamic(h, d, span);
        }
        match self.cx.ty.kind(h.ty).clone() {
            TyKind::Promise(v, _)
                if !t.is_some_and(|t| matches!(self.cx.ty.kind(t), TyKind::Promise(..))) =>
            {
                self.awaited_using_shares(&h);
                self.await_throws(&h);
                self.mk(H::Await(Box::new(h)), v, span)
            }
            _ if t.is_some_and(|t| self.yields_promise(t)) => h,
            // One that may be missing, one among other values, or one held in the value of a type
            // parameter (`param_promise.rs`).
            _ => {
                self.awaited_using_shares(&h);
                self.await_union_with(h, true, span, &mut |s, read, p| s.awaiting(read, p, span))
                    .or_else(|h| {
                        let ty = h.ty;
                        self.param_awaited(h, &mut |s, p| s.awaiting(p, ty, span))
                    })
                    .unwrap_or_else(|h| h)
            }
        }
    }

    /// Is the value a generator yields, of type `t`, a promise, or may it be one?
    fn yields_promise(&mut self, t: TyId) -> bool {
        let core = self.present_payload(t).unwrap_or(t);
        let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
        (members.iter()).any(|m| self.cx.ty.promise_payload(*m).is_some())
    }

    /// The value `e` returned from an async function whose result type is `ret` (not itself a
    /// promise): a promise (`return Promise.resolve(x)`, `return fetchIt()`) or a union holding
    /// one (`return fn()` with `fn: () => T | Promise<T>`) is adopted, as in JS (issue #1148).
    /// JS settles the function's promise as the returned one only after every enclosing scope
    /// is left (`finally` blocks, `using` disposal, closing the iterator of a `for…of`), and
    /// one microtask later than `return await` would. So the promise is stored and the scopes
    /// are left (a `break` out of the loop `wrap_adopted` puts around the body); after it the
    /// function takes one step and returns the awaited promise. A plain value of a union is
    /// returned at once, as `return 5` adds no steps in JS.
    pub(crate) fn async_returned(&mut self, e: &ast::Expr, ret: TyId) -> hir::Expr {
        let cleared = self.cleared_operand(e, ret == self.cx.ty.unit);
        let cond = returned_cond(e);
        let outer = std::mem::replace(&mut self.returned_cond, cond.map(|(at, _)| (at, ret)));
        let exp = self.returned_hint(e, ret);
        let h = match cleared {
            Some(x) => self.as_is_expr(x, Some(ret), Want::Move),
            None => self.expr(e, Some(exp), Want::Move),
        };
        self.returned_cond = outer;
        if cond.is_some() {
            // The `return` stays one: a branch may give a value.
            self.f.adopt_stmt = false;
            if h.ty == self.cx.ty.never {
                return h;
            }
        }
        // Its branches adopted their promises.
        if cond.is_some_and(|(_, whole)| whole) {
            return self.coerce(h, ret);
        }
        // An integer that a callback of the standard library returns (`returned`).
        if self.f.int_returns_number && self.cx.ty.is_int(h.ty) {
            return self.int_to_float(h, ret);
        }
        let span = h.span;
        // The promise is awaited after the enclosing `try` statements are left: what it
        // rejects with is thrown from the function, not into their `catch` blocks.
        let tries = std::mem::take(&mut self.f.tries);
        let dynamic =
            |s: &Self, t: TyId| matches!(s.cx.dynamic(t), Some(Dynamic::Any | Dynamic::Unknown));
        let h = match self.cx.ty.kind(h.ty) {
            TyKind::Promise(..) => {
                self.await_throws(&h);
                self.f.adopt_stmt = true;
                Ok(self.adopt(h, ret, span))
            }
            // An `any` or `unknown` may hold a promise (#924), adopted; into a typed result,
            // its value (or the value it holds) converts with a check (`adopt_dynamic`).
            _ if dynamic(self, h.ty) && self.adopts_dynamic(ret) => {
                Ok(self.adopt_dynamic(h, ret, span))
            }
            _ => {
                self.await_union_with(h, false, span, &mut |s, read, _| s.adopt(read, ret, span))
                    .or_else(|h| {
                        let ty = h.ty;
                        match awaited(e) {
                            // What an `await` gave is no promise.
                            true => Err(h),
                            false => {
                                self.param_awaited(h, &mut |s, p| s.return_held(p, (ty, ret), span))
                            }
                        }
                    })
            }
        };
        self.f.tries = tries;
        match h {
            Ok(h) if h.ty == self.cx.ty.never => h,
            Ok(h) | Err(h) => match cleared {
                Some(x) => self.cleared_return(h, x, ret),
                None => self.coerce(h, ret),
            },
        }
    }

    /// `h`, a union with a promise member or a promise that may be missing, returned from an
    /// async body whose inferred result is `ret` (`awaited_union`): as with a written result
    /// ([`Self::async_returned`]).
    pub(crate) fn inferred_union_return(&mut self, h: hir::Expr, ret: TyId) -> hir::Expr {
        let span = h.span;
        let tries = std::mem::take(&mut self.f.tries);
        let h = self.await_union_with(h, false, span, &mut |s, read, _| {
            s.adopt_as(read, ret, true, span)
        });
        self.f.tries = tries;
        match h {
            Ok(h) if h.ty == self.cx.ty.never => h,
            Ok(h) | Err(h) if ret == self.cx.ty.unit => self.dropped_value(h),
            Ok(h) | Err(h) => self.coerce(h, ret),
        }
    }

    /// `{ <adopted> = p; break <adopt>; }`: stores the returned promise `p` for the function to
    /// await once its scopes are left (`async_returned`); records how it is returned then.
    pub(crate) fn adopt(&mut self, p: hir::Expr, ret: TyId, span: Span) -> hir::Expr {
        self.adopt_as(p, ret, false, span)
    }

    /// [`Self::adopt`]; `inferred`: `ret` was made from the returned values, so a `void`
    /// promise gives its `undefined`.
    fn adopt_as(&mut self, p: hir::Expr, ret: TyId, inferred: bool, span: Span) -> hir::Expr {
        let (pty, unit, never) = (p.ty, self.cx.ty.unit, self.cx.ty.never);
        let payload = self.cx.ty.promise_payload(pty).unwrap_or(self.cx.ty.error);
        let slot_ty = self.cx.ty.option(pty);
        let slot = self.new_local("<adopted>", slot_ty, true, span, LocalKind::Temp);
        let bind = self.new_local("<adopted>", pty, false, span, LocalKind::Bind);
        // After the scopes: one step (`await Promise.resolve()`), then `await p`.
        let hop = match self.cx.prelude.get("promiseResolveVoid").cloned() {
            Some(Item::Def(d)) => {
                let mut report = |s: &mut Self, _: &str, expected: TyId, found: &hir::Expr| {
                    s.report_mismatch(expected, found);
                };
                let call = self.call_checked(d, vec![], span, &mut report);
                Some(self.mk(H::Await(Box::new(call)), unit, span))
            }
            _ => None,
        };
        let read = self.mk(H::Local(bind, hir::UseMode::Move), pty, span);
        let awaited = self.mk(H::Await(Box::new(read)), payload, span);
        let awaited = match inferred {
            true => self.beside_nothing(awaited, ret),
            false => self.coerce(awaited, ret),
        };
        let stmts = hop
            .into_iter()
            .map(|h| hir::Stmt {
                kind: hir::StmtKind::Expr(h),
                span,
            })
            .collect();
        let value = self.mk(
            H::Block(hir::Block {
                stmts,
                value: Some(Box::new(awaited)),
                span,
            }),
            ret,
            span,
        );
        self.f
            .adopted
            .push(crate::body::Adopted { slot, bind, value });
        let which = self.adopt_which(span);
        let i32_ = self.cx.ty.i32;
        let site = self.mk(
            H::Lit(hir::Lit::Int(self.f.adopted.len() as u128)),
            i32_,
            span,
        );
        let which = self.mk(H::Local(which, hir::UseMode::BorrowMut), i32_, span);
        let mark = self.mk(
            H::Assign {
                place: Box::new(which),
                value: Box::new(site),
            },
            unit,
            span,
        );
        let place = self.mk(H::Local(slot, hir::UseMode::BorrowMut), slot_ty, span);
        let some = self.mk(H::WrapSome(Box::new(p)), slot_ty, span);
        let store = self.mk(
            H::Assign {
                place: Box::new(place),
                value: Box::new(some),
            },
            unit,
            span,
        );
        let stmts = vec![
            hir::Stmt {
                kind: hir::StmtKind::Expr(store),
                span,
            },
            hir::Stmt {
                kind: hir::StmtKind::Expr(mark),
                span,
            },
            hir::Stmt {
                kind: hir::StmtKind::Break(Some(crate::body::ADOPT_LABEL.to_string())),
                span,
            },
        ];
        self.mk(
            H::Block(hir::Block {
                stmts,
                value: None,
                span,
            }),
            never,
            span,
        )
    }

    /// The function's `<adopt_which>` local: which stored promise is adopted (`Frame::adopt_which`).
    pub(crate) fn adopt_which(&mut self, span: Span) -> LocalId {
        if let Some(w) = self.f.adopt_which {
            return w;
        }
        let i32_ = self.cx.ty.i32;
        let w = self.new_local("<adopt_which>", i32_, true, span, LocalKind::Temp);
        self.f.adopt_which = Some(w);
        w
    }

    /// Awaiting rethrows the promise's rejection: a directly awaited async call throws what the
    /// function throws (inferred with it); any other promise what its type says.
    pub(crate) fn await_throws(&mut self, h: &hir::Expr) {
        if let H::Call {
            callee: Callee::Def(d, targs),
            ..
        } = &h.kind
        {
            if self.is_async_fn(*d) {
                self.throw_src(ThrowSrc::Call(*d, targs.clone(), h.span));
                return;
            }
        }
        if let Some(e) = self.cx.ty.promise_error(h.ty) {
            if e != self.cx.ty.never {
                self.throw_src(ThrowSrc::Direct(e, h.span));
            }
            self.await_origins(h);
        }
    }

    /// `Promise.allSettled(ps)` / `Promise.any(ps)`: calls of `promiseAllSettled`
    /// (std/prelude/promise.velt) / `promiseAny` (std/lang/promise/any.velt), so a directly
    /// awaited `Promise.any` throws like any async call.
    pub(crate) fn prelude_call(
        &mut self,
        name: &str,
        what: &str,
        type_args: &[TyId],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let found = self.cx.prelude.get(name).cloned();
        let Some(Item::Def(d)) = found.or_else(|| self.cx.std_def(name)) else {
            self.cx
                .err(format!("`{what}` needs the prelude (std/prelude)"), span);
            self.collect_iterable_args = false;
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        let c = self.fn_callable(d, format!("`{what}`"), span);
        let mut slots = vec![None; c.slot_names.len()];
        for (slot, t) in slots.iter_mut().zip(type_args) {
            *slot = Some(*t);
        }
        let ck = self.check_call(&c, slots, args, exp, span);
        self.note_async_args(d, &ck.args);
        self.call_throws(d, &ck.type_args, ck.ret, span);
        let kind = H::Call {
            callee: Callee::Def(d, ck.type_args),
            args: ck.args,
        };
        let h = self.mk(kind, ck.ret, span);
        // The reasons `allSettled` reports are values: their type as written, without the
        // traps' error-set variables (`coerce_vars.rs`).
        self.written_trap_vars(h)
    }

    /// In the root file's top-level statements, outside any function (`renderAll();` there is
    /// Node's way to start the program's async work: it runs to the end before the program
    /// exits, as a dropped promise does; `module_scripts::is_root_script`)? The generated
    /// function's name has an empty span; a `main` the file declares is an ordinary function.
    fn at_root_top_level(&self) -> bool {
        let generated = self.body_def.is_some_and(|d| {
            matches!(self.cx.info.get(d.0 as usize), Some(DefInfo::Fn(f))
                if f.name_span.lo == f.name_span.hi)
        });
        self.outer.is_empty()
            && (self.fn_name == "main" || self.fn_name == velt_syntax::SCRIPT_MAIN)
            && generated
            && crate::module_scripts::is_root_script(self.cx, self.module)
    }

    /// `f();` where `f()` is a promise: an error (a dropped promise's result and errors would be
    /// lost), with the fixes `await f()` and `spawn(f())`. `spawn(...)` itself may be dropped: the
    /// task keeps running.
    pub(crate) fn check_floating(&mut self, e: &ast::Expr, h: &hir::Expr) {
        let (promise, array) = match self.cx.ty.kind(h.ty) {
            TyKind::Promise(..) => (true, false),
            TyKind::Array(t) => (matches!(self.cx.ty.kind(*t), TyKind::Promise(..)), true),
            _ => (false, false),
        };
        let spawned = matches!(
            h.kind,
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::Spawn),
                ..
            }
        );
        if !promise || spawned || self.is_promise_callback_call(e, h) || self.at_root_top_level() {
            return;
        }
        let mut d = Diagnostic::error(
            "floating promise: this promise is neither awaited nor spawned",
            e.span,
        )
        .with_note("its result, and any error it throws, would be lost");
        let code = floating_code(e);
        // `scope.spawn(p)` already started a task: wrapping its handle in `spawn(...)` would not
        // help, so keep the handle instead.
        let starts_task = match &h.kind {
            H::Call {
                callee: Callee::Def(d, _),
                ..
            } => self.is_scope_spawn(*d),
            _ => false,
        };
        let (wait, background) = match &code {
            Some(c) if starts_task => (
                format!("to wait for it: `await {c}`"),
                format!("to let it run: keep its handle (`const task = {c};`) and await it later"),
            ),
            _ if array => (
                "to wait for them: `await Promise.all(...)`".to_string(),
                "to run each in the background: `spawn(...)` it".to_string(),
            ),
            Some(c) => (
                format!("to wait for it: `await {c}`"),
                format!("to run it in the background: `spawn({c})`"),
            ),
            None => (
                "to wait for it: put `await` in front".to_string(),
                "to run it in the background: wrap it in `spawn(...)`".to_string(),
            ),
        };
        if self.f.is_async {
            d = d.with_note(wait);
        }
        self.cx.error(d.with_note(background));
    }

    /// Is `d` the standard library's `TaskScope.spawn`?
    fn is_scope_spawn(&self, d: DefId) -> bool {
        let f = self.cx.fn_info(d);
        let name = f.name.rsplit("::").next().unwrap_or(&f.name);
        name == "TaskScope.spawn" && self.cx.scopes[f.module].is_std
    }

    pub(crate) fn is_async_fn(&self, d: DefId) -> bool {
        self.cx
            .try_fn(d)
            .is_some_and(|f| f.is_async && f.kind != FnKind::Extern)
    }

    /// A call of `d<targs>` (result type `ret`) may throw here. An async function's errors
    /// surface where its promise is awaited: the promise's type carries them (`ret` is
    /// `Promise<T, E>`, built from what `d` was known to throw; checked after inference).
    pub(crate) fn call_throws(&mut self, d: DefId, targs: &[TyId], ret: TyId, span: Span) {
        self.note_effect();
        self.note_called(d);
        let f = self.cx.fn_info(d);
        if f.kind == FnKind::Extern || f.is_generator {
            // A generator's errors come out of `next()`, not out of the call creating it.
            return;
        }
        if self.cx.scopes[f.module].is_std
            && velt_common::std_hooks::is_text_fault(&f.name)
            && (!velt_common::std_hooks::is_text_fault(&self.fn_name) || !self.outer.is_empty())
        {
            // `ToString`'s `TypeError`, a runtime fault (velt_common `std_hooks::text_faults`):
            // its `catch` is typed as for a call through `any` (catch_any.rs). A closure in one of
            // those functions (the `ToPrimitive` dispatch's `() => any` steps, any_prim.rs) is a
            // function of its own, which lowering faults in (velt_vir `fault_call`).
            let json = velt_common::std_hooks::is_json_fault(&f.name);
            self.f.json_calls += u32::from(json && !self.cx.scopes[self.module].is_std);
            if json {
                self.json_trap_src(targs, span);
            }
            self.note_any_call();
            return;
        }
        if self.cx.scopes[f.module].is_std
            && velt_common::std_hooks::fault_variant(&f.name).is_some()
        {
            // A `TypeError` of `Proxy` or `Reflect`, a runtime fault (velt_common
            // `std_hooks::fault_variants`): its `try` is typed as a frozen write's is
            // (catch_any.rs); what else the function throws counts as it does.
            self.note_frozen_fault();
            if let Some(trap) = velt_common::std_hooks::refused_trap(&self.cx.fn_info(d).name) {
                self.refusal_src(trap, span);
            }
        }
        if !self.rejects_through_promise(d) {
            self.throw_src(ThrowSrc::Call(d, targs.to_vec(), span));
            return;
        }
        let never = self.cx.ty.never;
        let observed = self.cx.ty.promise_error(ret).filter(|e| *e != never);
        let mut srcs = vec![ThrowSrc::Call(d, targs.to_vec(), span)];
        // A synchronous member of a promise group returns a `Promise<T>` written without an
        // error type, which rejects with what is stored into it (`throws::promise_sites`).
        let written = self.cx.ty.promise_error(self.cx.fn_info(d).ret);
        if let Some(w) = written.filter(|w| *w != never && !self.cx.fn_info(d).is_async) {
            let w = self.cx.subst(w, targs);
            srcs.push(ThrowSrc::Direct(w, span));
        }
        self.throw_check(ThrowCheck {
            srcs,
            observed,
            exact: true,
            span,
        });
    }

    /// Does calling `d` report its errors through the promise it returns instead of throwing:
    /// an async function, or a member of a promise dispatch group (a forwarder synthesized for
    /// an async interface default, throws/groups.rs `Group::promise`)?
    pub(crate) fn rejects_through_promise(&mut self, d: DefId) -> bool {
        let f = self.cx.fn_info(d);
        if f.kind == FnKind::Extern {
            return false;
        }
        f.is_async || self.cx.throw_groups().in_promise_group(d)
    }

    /// The result type of calling async function `d` (declared `Promise<T>`): `Promise<T, E>`
    /// with what `d` is known to throw now (in `d`'s generic context).
    pub(crate) fn async_call_ret(&mut self, d: DefId, ret: TyId) -> TyId {
        crate::body::returns::async_call_ret(self.cx, d, ret)
    }

    /// Places passed to the owned params of async function `def` (`args` in param order): see
    /// `FnInfo::soft_moves` (an async call copies an argument that is still needed afterwards).
    pub(super) fn note_async_args(&mut self, def: DefId, args: &[hir::Expr]) {
        let f = self.cx.fn_info(def);
        if !(f.is_async || f.is_generator) || f.kind == FnKind::Extern {
            return;
        }
        let modes: Vec<PassMode> = f.params.iter().map(|p| p.mode).collect();
        for (a, m) in args.iter().zip(modes) {
            let mut place = a;
            loop {
                place = match &place.kind {
                    H::WrapSome(x) | H::Upcast(x) | H::Downcast(x) => x,
                    // A narrowed union value passed as the union (the member re-wrapped).
                    H::Variant { args, .. } if args.len() == 1 && is_place(&args[0]) => &args[0],
                    _ => break,
                };
            }
            // A resource that is a shared value (an object with `[Symbol.dispose]`, a generator)
            // is shared like any object; one holding a promise cannot be.
            let soft = !self.cx.owns_resource(place.ty) || self.cx.is_shared_value(place.ty);
            if m == PassMode::Owned && is_place(place) && soft {
                self.soft_move(place, true);
            }
        }
    }

    /// `spawn(p)` starts promise `p` now; `spawn(async () => { ... })` starts a task body (an
    /// escaping async closure, so it may not mutate what it captures).
    pub(super) fn spawn_call(
        &mut self,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if args.len() > 2 {
            self.cx.error(
                Diagnostic::error(
                    format!("`spawn` takes 1 or 2 arguments, found {}", args.len()),
                    span,
                )
                .with_note("write `spawn(f())` or `spawn(f(), { worker: i })`"),
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        // `spawn(p, { worker })` (#211): the task pinned to a worker; the index is checked
        // after `p`, as its second argument, and passed to the runtime right before the spawn.
        if let [p, opts] = args {
            let worker = self.spawn_worker(p, opts);
            let mut e = self.spawn_call(std::slice::from_ref(p), exp, span);
            if let (Some(w), H::Call { args, .. }) = (worker, &mut e.kind) {
                args.push(w);
            }
            return e;
        }
        let [arg] = args else {
            return self.simple_intrinsic(Intrinsic::Spawn, "`spawn`", args, exp, span);
        };
        if as_arrow(arg).is_none() {
            let mut e = self.simple_intrinsic(Intrinsic::Spawn, "`spawn`", args, exp, span);
            if let H::Call { args, .. } = &mut e.kind {
                args.iter_mut()
                    .for_each(super::promise_same::unconvert_spawned);
            }
            self.no_spawned_generators(&e);
            self.spawned_promises(&e);
            if let H::Call { args, .. } = &mut e.kind {
                if let [p] = args.as_mut_slice() {
                    self.hand_on_spawned_callee(p);
                }
            }
            return e;
        }
        let ret = self
            .hint(exp)
            .filter(|t| matches!(self.cx.ty.kind(*t), TyKind::Promise(..)))
            .unwrap_or(self.cx.ty.error);
        let expected = self.cx.ty.fn_ptr(vec![], ret);
        let f = self.expr(arg, Some(expected), Want::Move);
        match self.cx.ty.kind(f.ty).clone() {
            TyKind::FnPtr { params, ret, .. }
                if params.is_empty() && self.cx.ty.promise_payload(ret).is_some() =>
            {
                let e = self.intrinsic(Intrinsic::Spawn, vec![f], ret, span);
                self.spawned_promises(&e);
                e
            }
            TyKind::Error => self.error_expr(span),
            _ => {
                let found = self.cx.display(f.ty);
                self.cx.error(
                    Diagnostic::error(
                        format!("`spawn` needs a promise or an async task body, found `{found}`"),
                        f.span,
                    )
                    .with_note("write `spawn(async () => { ... })` or `spawn(asyncFn(args))`"),
                );
                self.error_expr(span)
            }
        }
    }
}

impl FnCx<'_, '_> {
    /// `spawn(g())` through a function value `g` (also in either branch of a conditional): the
    /// task needs `g`'s captures of its own. `g` is taken (a soft move): moved to the task when
    /// this is its last use, so a capture nothing else uses moves with it, and shared, then
    /// copied for the task, when `g` is used again (velt_vir callee.rs `call_indirect`).
    fn hand_on_spawned_callee(&mut self, p: &mut hir::Expr) {
        match &mut p.kind {
            H::If { then, els, .. } => {
                self.hand_on_spawned_callee(then);
                self.hand_on_spawned_callee(els);
            }
            H::Block(b) if b.stmts.is_empty() => {
                if let Some(v) = b.value.as_deref_mut() {
                    self.hand_on_spawned_callee(v);
                }
            }
            H::Call {
                callee: Callee::Indirect(f),
                ..
            } if is_place(f) => {
                crate::body::places::set_place_mode(f, hir::UseMode::Move);
                self.f.soft_moves.push(f.span);
            }
            _ => {}
        }
    }

    /// `spawn(f(args))` transfers the call's arguments (the receiver included) to the task's
    /// thread, copying what the caller still shares: none may hold a generator.
    fn no_spawned_generators(&mut self, h: &hir::Expr) {
        let H::Call { args, .. } = &h.kind else {
            return;
        };
        let mut calls = vec![];
        if let Some(p) = args.first() {
            spawned_calls(p, &mut calls);
        }
        let mut checks = vec![];
        for a in calls.into_iter().flatten() {
            let (place, coerced) = arg_place(a);
            let using = match place.kind {
                H::Local(l, _) => self.local_kind(l) == LocalKind::Using,
                _ => false,
            };
            checks.push((a.ty, a.span, place.span, coerced.map(|c| c.ty), using));
        }
        for (t, at, pspan, coerced, using) in checks {
            self.no_generator_copy(t, crate::body::GenCopy::Task, at);
            // A generator behind an interface value made here (`spawn(sum(gen()))` with
            // `sum(it: Iterable<T>)`): the same.
            if let Some(inner) = coerced.filter(|c| self.cx.holds_generator(*c)) {
                self.no_generator_copy(inner, crate::body::GenCopy::Task, at);
            }
            // A `using` variable is not shared with a task (its copy there would be disposed
            // too): moving it is the usual error.
            if using {
                self.f.using_shares.retain(|(s, _)| *s != pspan);
                self.f.soft_moves.retain(|s| *s != pspan);
            }
        }
    }

    /// Record that `place`, an object passed to an owned receiver or parameter, is shared with
    /// the call when it is used again (`FnInfo::soft_moves`). A `using` variable (other than
    /// its own `await using` cleanup) only with an async call awaited where it is made
    /// ([`awaited_using_shares`](Self::awaited_using_shares)): a stored promise would keep it
    /// past its block's end, where it is disposed. Moving one into a sync call stays an error.
    pub(super) fn soft_move(&mut self, place: &hir::Expr, is_async: bool) {
        if let H::Local(l, _) = place.kind {
            let decl = self.f.locals[l.0 as usize].span;
            let sync_using = self.local_kind(l) == LocalKind::Using && !self.awaited_using(place);
            if sync_using && place.span != decl {
                if is_async {
                    self.f.using_shares.push((place.span, l));
                }
                return;
            }
        }
        self.f.soft_moves.push(place.span);
    }

    /// Is `place` an `await using` variable? Its block awaits its `[Symbol.asyncDispose]()`
    /// at the end whoever shares it, so a stored promise may share it.
    fn awaited_using(&self, place: &hir::Expr) -> bool {
        matches!(place.kind, H::Local(l, _) if self.f.await_using.contains(&l))
    }

    /// `await call(...)`: the `using` variables passed to the call itself may be shared.
    pub(crate) fn awaited_using_shares(&mut self, h: &hir::Expr) {
        let H::Call { args, .. } = &h.kind else {
            return;
        };
        let spans: Vec<Span> = args.iter().map(|a| arg_place(a).0.span).collect();
        let pending = std::mem::take(&mut self.f.using_shares);
        for (s, l) in pending {
            match spans.contains(&s) {
                true => self.f.soft_moves.push(s),
                false => self.f.using_shares.push((s, l)),
            }
        }
    }

    /// End of a body: a `using` variable passed to an async call that is not awaited where it
    /// is made is an error.
    pub(crate) fn finish_using_shares(&mut self) {
        for (s, l) in std::mem::take(&mut self.f.using_shares) {
            let local = &self.f.locals[l.0 as usize];
            let (name, decl) = (local.name.clone(), local.span);
            self.cx.error(
                Diagnostic::error(
                    format!("`{name}` is declared with `using`: an async call that keeps it must be awaited here"),
                    s,
                )
                .with_label(decl, "declared with `using` here")
                .with_note(format!(
                    "`{name}` is disposed at the end of its block, and a stored or returned promise could still be using it then: await the call here (`await ...`), or declare `{name}` with `const` to keep it as long as the promise needs it"
                )),
            );
            // Reported: not again as a move out of the `using` declaration.
            self.f.soft_moves.push(s);
        }
    }
}

/// The place an argument passes (under re-wrapping: `Some`, an up- or downcast, a union member), and
/// the interface value coercion it went through, if any.
/// The argument lists of the calls `spawn(p)` starts: `p`'s, or each branch's of a conditional
/// (`spawn(c ? f(x) : g(y))`, https://veltlang.com/docs/reference/async/) and of a block's value (also
/// `crate::weak_threads`).
pub(crate) fn spawned_calls<'e>(p: &'e hir::Expr, out: &mut Vec<&'e [hir::Expr]>) {
    match &p.kind {
        H::Call { args, .. } => out.push(args),
        H::If { then, els, .. } => {
            spawned_calls(then, out);
            spawned_calls(els, out);
        }
        H::Block(b) => {
            if let Some(v) = &b.value {
                spawned_calls(v, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn arg_place(a: &hir::Expr) -> (&hir::Expr, Option<&hir::Expr>) {
    let mut place = a;
    let mut coerced = None;
    loop {
        place = match &place.kind {
            H::WrapSome(x) | H::Upcast(x) | H::Downcast(x) => x,
            H::ToDyn { expr, .. } => {
                coerced = Some(&**expr);
                expr
            }
            H::Variant { args, .. } if args.len() == 1 && is_place(&args[0]) => &args[0],
            _ => break,
        };
    }
    (place, coerced)
}

/// `f(...)` / `obj.method(...)` for the floating-promise fixes, if the callee has a short name.
fn floating_code(e: &ast::Expr) -> Option<String> {
    let ast::ExprKind::Call { callee, .. } = &e.kind else {
        return None;
    };
    let name = source_text(callee);
    (!name.contains("the value")).then(|| format!("{name}(...)"))
}

/// Is `e` an `await`, possibly parenthesized?
fn awaited(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Await(_) => true,
        ast::ExprKind::Paren(inner) => awaited(inner),
        _ => false,
    }
}
