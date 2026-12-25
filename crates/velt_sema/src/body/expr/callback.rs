//! Functions passed as callbacks whose type differs from the expected function type the way TS
//! allows. Every case is one adaptation: the function is wrapped in an arrow typed by the
//! expected type, so the closure's own rules (captures, ownership, async) apply to the wrapper
//! as to any arrow.
//!
//! A **function value** is wrapped as `(p0, …) => f(p0, …)` ([`FnCx::callback_adapter`]): a
//! module-level function is called by its name, any other value is read once into a hidden
//! local where it is passed (a later assignment to its variable doesn't change the callback,
//! as in JS). It is wrapped when
//! - the expected type passes more parameters (`xs.map(double)`, `map` passes `(x, i)`): `f`
//!   gets the leading ones;
//! - it takes more parameters than the expected type passes, all of them optional or with
//!   defaults (`setTimeout(tick, 10)` with `function tick(n?: number)`): `f` gets none of them;
//!   a standard timer calls its callback with no arguments, so there the required ones may be
//!   left out too when each admits `undefined`, which they get (`setTimeout(resolve, 10)` with
//!   a promise's `resolve: (value: unknown) => void`, as in Node);
//! - a standard callback passes an index, an integer, where `f` takes a `number` or a type
//!   parameter's value (`xs.map(row)` with `row(x: T, i: number)`): it gets a `number`, as an
//!   arrow's parameter there is one;
//! - the expected type returns `void` and `f` returns a value: it is dropped;
//! - the expected type returns a union with `f`'s result as a member (`(x) => Resp` for
//!   `(x) => Resp | Promise<Resp>`): it converts;
//! - a standard timer expects the promise to run (`() => Promise<void>`) and `f` is not `async`
//!   (`setTimeout(tick, 10)`): the wrapper is checked as an `async` arrow ([`void task`]);
//!
//! An **arrow** is checked against the expected type itself; the cases that need more are
//! - an `async` arrow where the function type returns `void` (`onClick: () => void`) or a union
//!   with one promise member (`(n) => View | Promise<View>`) ([`FnCx::async_arrow_callback`]):
//!   it is an async closure held in a hidden local `f`, wrapped as `(p…) => f(p…)` (the
//!   promise converts to the union) or `(p…) => { const p = f(p…); }` (the started promise
//!   runs to completion on its own, as in JS). Wrapping the closure value, rather than nesting
//!   its body in another arrow, keeps its capture rules: each call of an async closure that may
//!   run on another thread copies what it captured;
//! - an arrow that is not `async` whose declared result type is a member of the expected union
//!   (`(req): Response => …`): checked against that member, then wrapped;
//! - an arrow that is not `async` passed to a standard timer, which takes the promise to run
//!   (#501): it is checked as an `async` arrow ([void task]), its expression body as a
//!   statement, awaited when it is a promise (`() => save(doc)` runs `save` to completion).
//!
//! [void task]: FnCx::void_task_body

use velt_syntax::ast;

use super::args::as_arrow;
use super::callback_wrap::{plan, wrapper, Arg, Plan, Shape};
use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind, Want};
use crate::collect::ret_infer::stmt_returns_value;
use crate::ctx::Item;
use crate::hir::{self, DefId, ExprKind as H, StmtKind as S, TyId, TyKind};

/// What a callee does with a callback argument (`FnCx::std_callback_arg`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallbackMode {
    /// Calls it.
    Plain,
    /// A standard timer: runs the promise it returns.
    Task,
}

/// What a wrapper calls.
pub(super) enum Callee {
    /// A module-level function, by name.
    Named(ast::Expr),
    /// A function value, read once (and the closure a closure `const` holds).
    Value(hir::Expr, Option<DefId>),
}

/// How a wrapper calls the function it wraps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wrap {
    /// `(p…) => f(p…)`.
    Call,
    /// `(p…) => { const p = f(p…); }`: the started promise runs on its own.
    Discard,
    /// `() => f()` checked as an async arrow (a timer's task).
    Task,
}

/// The timer functions whose first parameter is the callback.
const TIMERS: [&str; 3] = ["setTimeout", "setInterval", "setImmediate"];

/// An expression with `span` and no node of its own.
pub(super) fn synth(kind: ast::ExprKind, span: velt_common::Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// Is `e` a name or a path of names (`f`, `C.s`)?
pub(super) fn is_name(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) => true,
        ast::ExprKind::Member { object, .. } => is_name(object),
        _ => false,
    }
}

impl FnCx<'_, '_> {
    /// The function value `arg` adapted to the function type `expected`, when the two differ
    /// in a way TS allows (see the module docs): the value is evaluated once into a hidden local
    /// and wrapped. `mode` says what the callee does with it. `None` when no adapter is needed
    /// (or `arg` is an arrow, which `closure` adapts, but for a timer's: `timer_task.rs`).
    pub(super) fn callback_adapter(
        &mut self,
        arg: &ast::Expr,
        expected: TyId,
        mode: CallbackMode,
    ) -> Option<hir::Expr> {
        let task = mode == CallbackMode::Task;
        if as_arrow(arg).is_some() {
            return if task {
                self.task_value(arg, expected)
            } else {
                None
            };
        }
        // `ns.f` (a function of a namespace import) is the function `f`, by name.
        let resolved = self
            .without_namespace(arg)
            .filter(|e| matches!(e.kind, ast::ExprKind::Ident(_)));
        let arg = resolved.as_ref().unwrap_or(arg);
        // `f?: (s: string) => void` is `((s: string) => void) | null`: adapt to the function type.
        let exp = expected;
        let expected = self.cx.ty.core(expected).unwrap_or(expected);
        let TyKind::FnPtr {
            params: want_tys,
            ret: want_ret,
            rest: want_rest,
            ..
        } = self.cx.ty.kind(expected).clone()
        else {
            return None;
        };
        let want = Shape::of(want_tys.len(), want_rest);
        // The type of each rest argument, which the wrapper may read one by one.
        let elem = want_tys
            .last()
            .filter(|_| want.rest)
            .and_then(|t| self.cx.ty.array_elem(*t));
        let n = want.fixed;
        if let Some(h) = self.frameless_named_widened(arg, exp) {
            return Some(h);
        }
        let to_void = want_ret == self.cx.ty.unit;
        // The result matters only for `void` (dropped), union results (widened) and tasks.
        let widening = {
            let inner = self.cx.ty.core(want_ret).unwrap_or(want_ret);
            inner != want_ret || self.cx.union_def(inner).is_some()
        };
        let Some(sig) = self.named_fn_sig(arg, to_void || widening || task) else {
            return if task {
                self.task_value(arg, exp)
            } else {
                None
            };
        };
        // A generic function is wrapped where the call drops an argument or converts the index:
        // the wrapper calls it by name, which infers its type parameters.
        let drops = !want.rest && !sig.rest && want.fixed > sig.params.len();
        let index = self.takes_index(&sig.params);
        if sig.generic && !drops && !index {
            return None;
        }
        // One that fits as it is, with the index the integer that is passed
        // (`const ps: [string, i64][] = xs.map(pair)`).
        let known = index && !self.cx.ty.has_error(want_ret);
        if sig.generic && known && self.fits_unwrapped(arg, exp) {
            return None;
        }
        let ret_known = sig
            .ret
            .filter(|r| !self.cx.ty.is_bottom(*r) && !self.cx.ty.has_error(*r));
        let returns_promise = ret_known.is_some_and(|r| self.cx.ty.promise_payload(r).is_some());
        let drops_result = to_void && ret_known.is_some_and(|r| r != self.cx.ty.unit);
        let widens_result = ret_known.is_some_and(|r| self.result_widens(r, want_ret));
        // A sync function where a timer wants the promise to run: checked as an async arrow.
        // One whose promise holds a value is awaited in it, and the value dropped.
        let becomes_task = task && !ret_known.is_some_and(|r| self.is_task(r));
        // A timer passes no arguments: required parameters that admit `undefined` get it.
        let undefined_args = match task && !want.rest && sig.required > n {
            true if self.admit_undefined(&sig.params[n..sig.required]) => sig.required - n,
            _ => 0,
        };
        if sig.required > n && !want.rest && undefined_args == 0 {
            return None;
        }
        // A function whose value fills in its defaults (`any_defaults::value_entry`) takes
        // `undefined` for them as it is: the value itself, the same function wherever it is taken.
        let entry_fills = |s: &mut Self| match s.named_plain_fn(arg) {
            Some(hir::FnWrapped::Fn(e, _)) => crate::any_defaults::value_target(s.cx, e) != e,
            _ => false,
        };
        if sig.shape() == want
            && !index
            && !drops_result
            && !widens_result
            && !becomes_task
            && (!self.defaults_take_undefined(&sig, &want_tys) || entry_fills(self))
        {
            return None;
        }
        let Some(mut args) = self.adapter_args(want, elem, &sig, arg) else {
            return Some(self.error_expr(arg.span));
        };
        // A trailing `void` parameter is left out (`resolve()` of a `Promise<void>`).
        let unit = self.cx.ty.unit;
        let passes_undefined = match undefined_args {
            0 => 0,
            k => (sig.params[n..n + k].iter())
                .rposition(|&t| t != unit)
                .map_or(0, |i| i + 1),
        };
        for arm in &mut args.arms {
            arm.extend((0..passes_undefined).map(|_| Arg::Undefined));
        }
        let wrap = if becomes_task {
            Wrap::Task
        } else if to_void && returns_promise {
            // An async function as a `void` callback: the promise it starts runs on its own.
            Wrap::Discard
        } else {
            Wrap::Call
        };
        let callee = self.callback_callee(arg);
        if let (Callee::Value(v, _), Wrap::Call) = (&callee, wrap) {
            self.bind_async_value(v);
        }
        // A `() => R` that may be a rest wrapper (`rest_wrappers.rs`).
        if let Callee::Value(v, _) = &callee {
            if wrap == Wrap::Call && passes_undefined == 0 && self.adapts_rest(v.ty, expected) {
                let exact = self.exact_fn(v);
                (self.cx).note_fn_widen_unwrapping(v.ty, expected, arg.span, exact);
                let Callee::Value(v, _) = callee else {
                    unreachable!("ICE: callee changed");
                };
                let h = self.unwrapping_adapter(v, expected);
                return Some(self.coerce(h, exp));
            }
        }
        // `crate::fn_hiding`: parameters the wrapper passes nothing, or a value's type passed
        // more arguments than it lists (a declared function's own parameters are its type's).
        // Optional ones or ones with defaults: the wrapper gets a rest entry (`hidden_entry.rs`).
        let own = sig.shape();
        let hides = !want.rest && (own.rest || own.fixed > want.fixed);
        let entry = hides && !own.rest && wrap == Wrap::Call && passes_undefined == 0;
        if entry {
            self.wrap_entry = Some((own.fixed, sig.required));
        }
        // What the value is, followed by the pass (`exact_fn`): the closure a `const` names may
        // be one it holds a wrapper of.
        if let Callee::Value(v, _) = &callee {
            let exact = self.exact_fn(v);
            self.cx.note_fn_widen(v.ty, expected, arg.span, exact);
        }
        let w = match callee {
            // A value that may hold an earlier hide's function, which keeps every argument
            // (`rehide`).
            Callee::Value(v, closure) if entry => {
                let wrap_entry = self.wrap_entry.take();
                let other = |s: &mut Self, held: hir::Expr| {
                    s.wrap_entry = wrap_entry;
                    s.wrap(Callee::Value(held, closure), want, &args, wrap, Some(exp))
                };
                match self.rehide(v, expected, other) {
                    Ok(h) => h,
                    Err(v) => {
                        self.wrap_entry = wrap_entry;
                        self.wrap(Callee::Value(v, closure), want, &args, wrap, Some(exp))
                    }
                }
            }
            callee => self.wrap(callee, want, &args, wrap, Some(exp)),
        };
        self.wrap_entry = None;
        match std::mem::take(&mut self.entry_made) {
            true => self.cx.note_hidden_entry(expected, arg.span, None),
            false if hides => self.cx.note_hide(expected, arg.span, own.rest),
            false => {}
        }
        Some(w)
    }

    /// Does function `arg` check as a value of type `exp`, as it is?
    fn fits_unwrapped(&mut self, arg: &ast::Expr, exp: TyId) -> bool {
        let index = self.std_callback.take();
        let fits = self.trial_with(|s| s.expr_coerce(arg, exp, crate::body::Want::Borrow).ty);
        self.std_callback = index;
        fits.is_some()
    }

    /// Does a function taking `params` get an index of the standard callback it is passed as
    /// (`std_callback`) for a parameter that is no integer?
    pub(super) fn takes_index(&self, params: &[TyId]) -> bool {
        let Some(index) = &self.std_callback else {
            return false;
        };
        (params.iter().zip(index)).any(|(&t, &i)| i && !self.cx.ty.is_int(t))
    }

    /// What a wrapper of the function `arg` names calls: a module-level function by its name
    /// (it can't be reassigned, and a call by name fills in defaults), a local's value read
    /// once (a closure `const` keeps filling in its parameters' defaults).
    fn callback_callee(&mut self, arg: &ast::Expr) -> Callee {
        // `C.f` / `this.f` naming a static method (`static_method_sig`): called by name, as
        // `this` in a static method can't be a value.
        if matches!(
            &arg.kind,
            ast::ExprKind::Member {
                optional: false,
                ..
            }
        ) {
            return Callee::Named(arg.clone());
        }
        if let ast::ExprKind::Ident(id) = &arg.kind {
            if !self.is_local_name(&id.name) {
                // A module variable's function is read once, as a local's.
                let item = self.cx.lookup_item_at(self.module, &id.name, id.span);
                let global = match item {
                    Some(Item::Def(d)) if self.cx.global(d).is_some() => d,
                    _ => return Callee::Named(arg.clone()),
                };
                let v = self.expr(arg, None, Want::Borrow);
                // A constant holds one arrow, as a local's: the wrapper throws what that does,
                // not what a function of its type may.
                let closure = self.global_closure_const(global);
                return Callee::Value(self.share_if_place(v), closure);
            }
            let closure = self.local_closure_const(&id.name);
            return Callee::Value(self.callback_value(arg), closure);
        }
        Callee::Value(self.callback_value(arg), None)
    }

    /// The arrow the module constant `d` holds, if it is one, also by another's name (`const g = f`).
    pub(super) fn global_closure_const(&self, mut d: DefId) -> Option<DefId> {
        // Constants that name each other in a cycle hold nothing.
        for _ in 0..16 {
            let mut init = self.cx.global(d).filter(|g| !g.mutable)?.init.as_ref()?;
            while let H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } = &init.kind
            {
                init = args.first()?;
            }
            match init.kind {
                H::Closure(c) => return Some(c),
                H::Global(next) => d = next,
                _ => return None,
            }
        }
        None
    }

    /// The function value `arg` names, read once for a wrapper: a variable still used
    /// afterwards passes a copy (JS shares the function).
    pub(super) fn callback_value(&mut self, arg: &ast::Expr) -> hir::Expr {
        let v = self.expr(arg, None, Want::Move);
        if is_place(&v) {
            self.f.soft_moves.push(v.span);
        }
        v
    }

    /// The wrapper arrow of shape `want` calling `callee` with `args`, checked against `exp`. A value is held in a hidden local first: `{ const f = value; (p0, …) => f(p0, …) }`;
    /// the wrapper owns `f` (it outlives the block).
    pub(super) fn wrap(
        &mut self,
        callee: Callee,
        want: Shape,
        plan: &Plan,
        wrap: Wrap,
        exp: Option<TyId>,
    ) -> hir::Expr {
        // A function taking parameters the wrapper's type doesn't list (`callback_adapter`).
        let entry_of = self.wrap_entry.take().filter(|_| wrap == Wrap::Call);
        let (value, closure, call) = match callee {
            Callee::Named(e) => (None, None, e),
            Callee::Value(v, closure) => {
                // A closure literal wrapped: calls through the hidden local are calls of it.
                let closure = closure.or(match &v.kind {
                    H::Closure(c) => Some(*c),
                    _ => None,
                });
                let name = ast::Ident {
                    name: format!("#callback{}", self.f.locals.len()),
                    span: v.span,
                };
                let span = v.span;
                (
                    Some((v, name.clone())),
                    closure,
                    synth(ast::ExprKind::Ident(name), span),
                )
            }
        };
        let span = call.span;
        let own = match &value {
            Some((v, _)) => self.fn_params_of(v.ty),
            None => self.named_fn_params(&call),
        };
        let exp = exp.map(|e| self.fill_unknown_params(e, &own));
        self.push_scope();
        let bound = value.map(|(v, name)| {
            let local = self.declare_local(&name, v.ty, LocalKind::Const);
            if let Some(c) = closure {
                self.f.closure_consts.insert(local, c);
            }
            if let H::FnRef(d, args) = &v.kind {
                self.f.fn_consts.insert(local, (*d, args.clone()));
            }
            (local, v)
        });
        let named_call = call.clone();
        let arrow = wrapper(call, want, plan, wrap == Wrap::Discard, span);
        match wrap {
            Wrap::Task => self.void_task = Some(arrow.span),
            Wrap::Call | Wrap::Discard => {}
        }
        self.note_wrapper_shape(&arrow, closure, &named_call);
        let mut w = self.closure(&arrow, exp, true);
        // A function value converted to another function type (#943, `FreshClosure`).
        if let (Some((_, v)), Some(to)) = (&bound, exp) {
            let from = v.ty;
            self.mark_converts(&mut w, from, to);
        }
        // The wrapper stands for what it calls (`hir::Program::fn_wrappers`).
        let wrapped = match &bound {
            Some((local, _)) => Some(hir::FnWrapped::Local(*local)),
            None => self.named_plain_fn(&named_call),
        };
        // A function the wrapper calls by name gets what the wrapper's callers pass (two params
        // may be one object), as when it is a value itself: so it is one, and so is the entry
        // that fills in its defaults (`any_defaults::value_entry`).
        if let Some(hir::FnWrapped::Fn(d, targs)) = &wrapped {
            crate::any_defaults::note_fn_value(self.cx, *d, targs, span);
        }
        // A function taking parameters the wrapper's type doesn't list: its rest entry.
        let entry = entry_of.and_then(|own| self.wrapper_entry(&named_call, own, &w, span));
        let wrapped = match (wrapped, entry) {
            (Some(hir::FnWrapped::Local(l)), Some(e)) => Some(hir::FnWrapped::HiddenLocal(l, e)),
            (Some(hir::FnWrapped::Fn(d, t)), Some(e)) => Some(hir::FnWrapped::HiddenFn(d, t, e)),
            (_, Some(e)) => Some(hir::FnWrapped::Hidden(e)),
            (w, None) => w,
        };
        if let Some(wrapped) = wrapped {
            self.mark_wraps(&mut w, wrapped);
        }
        if let (Some(e), H::Closure(c)) = (entry, &w.kind) {
            (self.cx.generic_fns.wrappers).insert(e, hir::FnWrapped::Entry(*c));
            self.entry_made = true;
        }
        self.pop_scope();
        let Some((local, value)) = bound else {
            return w;
        };
        if let H::Closure(c) = &w.kind {
            if matches!(&value.kind, H::Closure(inner) if self.cx.fn_info(*inner).is_async) {
                self.cx.callback_wrappers.insert(*c, value.ty);
            }
        }
        let ty = w.ty;
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: S::Let {
                    local,
                    init: Some(value),
                },
                span,
            }],
            value: Some(Box::new(w)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// Checking a module-level constant or a field initializer itself (not a closure body in
    /// it): there is no frame to hold the hidden local a wrapper keeps its function in.
    pub(super) fn frameless(&self) -> bool {
        self.detached && self.outer.is_empty()
    }

    /// The arrow `e` adapted where no frame holds a hidden local (`frameless`): the wrapper calls
    /// it in place, `(p…) => (e)(p…)`, with `e` checked as `inner` (a function of shape
    /// `want`). Outside any body `e` captures nothing, so making the closure at each call
    /// is the same as making it once.
    pub(super) fn immediate_wrapper(
        &mut self,
        e: &ast::Expr,
        inner: TyId,
        (want, plan): (Shape, &Plan),
        wrap: Wrap,
        exp: Option<TyId>,
    ) -> hir::Expr {
        let span = e.span;
        let callee = synth(ast::ExprKind::Paren(Box::new(e.clone())), span);
        let arrow = wrapper(callee, want, plan, wrap == Wrap::Discard, span);
        self.immediate_hint = Some((span, inner));
        let w = self.closure(&arrow, exp, true);
        self.immediate_hint = None;
        w
    }

    /// An `async` arrow where the function type returns `void` or a union with one promise
    /// member (see the module docs); `None` for any other expected type.
    pub(super) fn async_arrow_callback(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        let fn_ty = self.hint(exp)?;
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(fn_ty).clone()
        else {
            return None;
        };
        let discard = ret == self.cx.ty.unit;
        // `any` or `unknown` where no frame holds the hidden local that converting the
        // closure's function type would need (a module constant, #4021): the wrapper calls the
        // arrow in place, and the arrow's promise converts to the expected result.
        let top = self.frameless()
            && matches!(
                self.cx.dynamic(ret),
                Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
            );
        let promise = if discard || top {
            self.cx.ty.promise(ret)
        } else {
            self.promise_member(ret)?
        };
        let span = e.span;
        let shape = Shape::of(params.len(), rest);
        let async_ty = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret: promise,
            throws,
            rest,
        });
        // A `void` callback's promise rejects with what the arrow throws, and so does one
        // held as `any`.
        let async_ty = if discard || top {
            self.cx.ty.without_error_types(async_ty)
        } else {
            async_ty
        };
        if self.frameless() {
            let wrap = if discard { Wrap::Discard } else { Wrap::Call };
            // Its rejections go into the `Promise<T>` member written in the function type, as
            // below (#6186).
            self.cx.fn_sites.async_args.push((span, span));
            return Some(self.immediate_wrapper(e, async_ty, (shape, &shape.same()), wrap, exp));
        }
        // It takes what the function type it stands for takes (`Self::open_executor`).
        let open = self.cx.infers_any_error(fn_ty).then_some(span);
        let outer = std::mem::replace(&mut self.open_executor, open);
        let f = self.closure(e, Some(async_ty), true);
        self.open_executor = outer;
        // Its rejections go into the `Promise<T>` member written in the function type it is
        // stored as (`throws::promise_sites`).
        if let H::Closure(c) = &f.kind {
            let at = self.cx.fn_info(*c).span;
            self.cx.fn_sites.async_args.push((span, at));
        }
        // An error type still unknown (`E` of a generic callee's `T | Promise<T, E>`) is what the
        // async closure rejects with, now that it is checked: the wrapper is typed with it.
        let exp = match self.cx.ty.kind(f.ty).clone() {
            TyKind::FnPtr { ret: found, .. } if !discard && self.cx.ty.has_error(ret) => {
                Some(self.with_promise_member(fn_ty, ret, promise, found, span))
            }
            _ => exp,
        };
        let wrap = if discard { Wrap::Discard } else { Wrap::Call };
        Some(self.wrap(Callee::Value(f, None), shape, &shape.same(), wrap, exp))
    }

    /// An arrow that is not `async` whose declared result type is a member of the union the
    /// function type returns (`(req): Response => …` for `(req) => Response | Promise<Response>`),
    /// or any other type where the function type returns `any` or `unknown` and no frame holds
    /// a hidden local: checked as a function returning that type, then wrapped so its result
    /// converts.
    pub(super) fn declared_member_callback(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Arrow {
            ret: Some(ret),
            is_async: false,
            ..
        } = &e.kind
        else {
            return None;
        };
        let fn_ty = self.hint(exp)?;
        let TyKind::FnPtr {
            params: ptys,
            ret: want,
            throws,
            rest,
        } = self.cx.ty.kind(fn_ty).clone()
        else {
            return None;
        };
        let inner = self.cx.ty.core(want).unwrap_or(want);
        // Or another type where no frame holds a hidden local and `any` or `unknown` is expected
        // (`(x): Promise<number> => …` or `(x): number => …` in a module constant, #4021).
        let top = self.frameless()
            && matches!(
                self.cx.dynamic(want),
                Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
            );
        if inner == want && self.cx.union_def(inner).is_none() && !top {
            return None;
        }
        let declared = self.resolve_quiet(ret)?;
        let widens = match top {
            true => declared != want,
            false => self.result_widens(declared, want),
        };
        if !widens {
            return None;
        }
        let shape = Shape::of(ptys.len(), rest);
        let member_ty = self.cx.ty.intern(TyKind::FnPtr {
            params: ptys,
            ret: declared,
            throws,
            rest,
        });
        if self.frameless() {
            return Some(self.immediate_wrapper(
                e,
                member_ty,
                (shape, &shape.same()),
                Wrap::Call,
                exp,
            ));
        }
        let f = self.closure(e, Some(member_ty), true);
        let exp = match self.cx.ty.kind(f.ty).clone() {
            TyKind::FnPtr { ret: found, .. }
                if self.cx.ty.has_error(want) && self.cx.ty.promise_payload(found).is_some() =>
            {
                let member = self.promise_member(want).unwrap_or(found);
                Some(self.with_promise_member(fn_ty, want, member, found, e.span))
            }
            _ => exp,
        };
        let args = match self.cx.ty.kind(f.ty) {
            TyKind::FnPtr { params, rest, .. } => {
                let n = params.len();
                plan(shape, Shape::of(n, *rest), n, n - usize::from(*rest))
            }
            _ => shape.same(),
        };
        Some(self.wrap(Callee::Value(f, None), shape, &args, Wrap::Call, exp))
    }

    /// The type `t` names, without diagnostics or IDE records (the arrow's own check reports
    /// what is wrong with it).
    pub(in crate::body) fn resolve_quiet(&mut self, t: &ast::TypeExpr) -> Option<TyId> {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let r = self.resolve(t);
        mark.rollback(self.cx);
        (!self.cx.ty.has_error(r)).then_some(r)
    }

    /// The function type `fn_ty` (returning `ret`) with `ret`'s promise member `old` replaced
    /// by `new`, and an unknown error type it throws by `new`'s.
    fn with_promise_member(
        &mut self,
        fn_ty: TyId,
        ret: TyId,
        old: TyId,
        new: TyId,
        span: velt_common::Span,
    ) -> TyId {
        let TyKind::FnPtr {
            params,
            throws,
            rest,
            ..
        } = self.cx.ty.kind(fn_ty).clone()
        else {
            return fn_ty;
        };
        let inner = self.cx.ty.core(ret).unwrap_or(ret);
        let members: Vec<TyId> = match self.cx.union_members(inner) {
            Some(ms) => ms
                .into_iter()
                .map(|m| if m == old { new } else { m })
                .collect(),
            None => vec![new],
        };
        let ret = self.cx.union_of(&members, inner != ret, span);
        let throws = if self.cx.ty.has_error(throws) {
            self.cx.ty.promise_error(new).unwrap_or(self.cx.ty.never)
        } else {
            throws
        };
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// The promise member of `ret` when `ret` is not a promise but a union (or `T | null`) with
    /// exactly one promise member.
    pub(super) fn promise_member(&mut self, ret: TyId) -> Option<TyId> {
        if self.cx.ty.promise_payload(ret).is_some() || ret == self.cx.ty.error {
            return None;
        }
        let inner = self.cx.ty.core(ret).unwrap_or(ret);
        if self.cx.ty.promise_payload(inner).is_some() {
            return Some(inner);
        }
        let members = self.cx.union_members(inner)?;
        let mut promises = members
            .into_iter()
            .filter(|m| self.cx.ty.promise_payload(*m).is_some());
        match (promises.next(), promises.next()) {
            (Some(p), None) => Some(p),
            _ => None,
        }
    }

    /// For a call of a standard timer (`setTimeout`, …), whose callback is the promise to run:
    /// notes the callback argument (`task_callback`, and `void_task` for an arrow), for `closure` and `callback_adapter`.
    pub(super) fn std_callback_arg(&mut self, d: DefId, args: &[ast::Expr]) {
        let info = self.cx.fn_info(d);
        if !self.cx.scopes[info.module].is_std {
            return;
        }
        let name = info.name.rsplit("::").next().unwrap_or("");
        if !TIMERS.contains(&name) {
            return;
        }
        let Some(arg) = args.first() else {
            return;
        };
        self.task_callback = Some(arg.span);
        if let Some(a) = as_arrow(arg) {
            self.void_task = Some(a.span);
        }
    }

    /// How the callee uses the callback argument `arg` (`std_callback_arg`).
    pub(super) fn callback_mode(&self, arg: &ast::Expr) -> CallbackMode {
        if self.task_callback == Some(arg.span) {
            CallbackMode::Task
        } else {
            CallbackMode::Plain
        }
    }

    /// Is the arrow (its parts) a callback to check as an `async` one: not `async` (checked by
    /// the caller), no parameters, no result type but `void`, and no `return` with a value?
    pub(super) fn is_void_task(
        &self,
        params: &[ast::ArrowParam],
        ret: &Option<ast::TypeExpr>,
        body: &ast::ArrowBody,
    ) -> bool {
        params.is_empty()
            && ret.as_ref().is_none_or(super::timer_task::is_void)
            && match body {
                ast::ArrowBody::Expr(_) => true,
                ast::ArrowBody::Block(b) => !b.stmts.iter().any(stmt_returns_value),
            }
    }

    /// The body of an expression-bodied callback checked as `async`: the expression as a
    /// statement, awaited when it is a promise.
    pub(super) fn void_task_body(&mut self, e: &ast::Expr) -> hir::Block {
        let h = self.expr(e, None, Want::Move);
        let h = match self.cx.ty.kind(h.ty).clone() {
            TyKind::Promise(v, _) => {
                self.awaited_using_shares(&h);
                self.await_throws(&h);
                let span = h.span;
                self.mk(H::Await(Box::new(h)), v, span)
            }
            _ => h,
        };
        let span = h.span;
        hir::Block {
            stmts: vec![hir::Stmt {
                kind: S::Expr(h),
                span,
            }],
            value: None,
            span: e.span,
        }
    }
}
