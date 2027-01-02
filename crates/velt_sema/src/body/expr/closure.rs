//! Arrow functions. Each closure is its own `Def::Fn` (named `<enclosing fn>::{closure#N}`,
//! sharing the enclosing function's generics) checked in a nested frame; names of enclosing
//! locals become captures.
//!
//! Capture modes (https://veltlang.com/docs/reference/functions/ "Captures"):
//! - non-escaping (direct call argument to a function-typed parameter, or immediately called):
//!   mutated → `BorrowMut`, Copy → `Copy`, otherwise `Borrow`;
//! - escaping (stored / returned): Copy and never mutated → `Copy`, otherwise `Owned` (the
//!   captured variable is moved into the closure).
//!
//! Encoding: `FnDef::params` = one param per capture (local = `Capture::inner`, mode = capture
//! mode) followed by the declared params; body locals are numbered the same way (captures first).
//! The closure value's type is `FnPtr { declared params, ret, throws }` (its error type is the
//! one of the function type expected where it is created, else what its body throws).
//! Declared params: Copy ones are copied, other ones borrowed (`Borrow`) — also when the body
//! modifies them: a closure may be called with aliasing arguments, so its params never get
//! `BorrowMut`'s no-alias guarantee
//! (`LocalDef::mutable` records the modification instead; see `crate::ownership`).
//! Capture modes that depend on inferred mutation are finalized by `crate::ownership`.

use velt_common::Span;
use velt_syntax::ast;

use super::closure_captures::mutated_captures;
use super::closure_sig::Expected;
use super::jsx::{value_first, Writes};
use crate::body::stmt_shapes::void_op;
use crate::body::{FnCx, Frame, LocalKind, Want};
use crate::collect::fn_placeholder;
use crate::defs::{BodyState, DefInfo, FnKind};
use crate::hir::{self, DefId, ExprKind as H, LocalId, StmtKind as S, TyId, TyKind};

/// A checked closure, before its locals are renumbered (captures first).
pub(super) struct Checked {
    pub def: DefId,
    pub frame: Frame,
    pub block: hir::Block,
    pub declared: Vec<LocalId>,
    pub ptys: Vec<TyId>,
    pub ret: TyId,
    pub captures: Vec<hir::Capture>,
    pub is_async: bool,
    /// A generator function expression (`gen_closure.rs`): `Some(is_async)`.
    pub generator: Option<bool>,
    pub span: Span,
}

impl FnCx<'_, '_> {
    /// An arrow function (`e` is an `ast::ExprKind::Arrow`) where a value of type `exp` is
    /// expected; `escaping` when it is stored or returned rather than passed to a call.
    pub(crate) fn closure(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        escaping: bool,
    ) -> hir::Expr {
        self.note_closure_shape(e);
        self.note_key_uses(e, None);
        if self.memo_trials > 0 {
            return self.closure_in_trial(e, exp, escaping);
        }
        self.closure_checked(e, exp, escaping)
    }

    pub(super) fn closure_checked(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        escaping: bool,
    ) -> hir::Expr {
        let typed = self.left_out_typed(e, exp);
        let e = typed.as_ref().unwrap_or(e);
        if let Some(h) = self.instantiated_arrow(e, exp, escaping) {
            return h;
        }
        if self.is_generic_closure(e, exp) {
            return self.generic_closure(e, exp);
        }
        // Stored into a site, it throws into that one (`throws::fn_flows`); its body stores
        // nothing there.
        self.cx.note_closure_site(e.span, exp);
        let target = self.set_target(None);
        let h = self.closure_in(e, exp, escaping);
        self.set_target(target);
        if let Some(site) = target {
            self.cx.bind_async_arg(e.span, site);
        }
        if let hir::ExprKind::Closure(d) = h.kind {
            self.cx.note_closure_def(d, exp);
        }
        h
    }

    pub(super) fn closure_in(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        escaping: bool,
    ) -> hir::Expr {
        let ast::ExprKind::Arrow {
            params,
            ret,
            throws,
            body,
            is_async,
            ..
        } = &e.kind
        else {
            unreachable!("ICE: closure of a non-arrow expression")
        };
        crate::check_work::add_closure_check();
        // A member of a recursive closure group (`closure_group`).
        let member = self.pending_member.take();
        // An object-literal method using `this` (`literal_this.rs`).
        if super::literal_this::takes_this(e) {
            let at = super::literal_this::first_this(e);
            if self.method_this_ty(e.span, at).is_none() {
                return self.error_expr(e.span);
            }
        }
        // A rest parameter's type is checked as a function's is.
        if let Some(t) = params.last().filter(|p| p.rest).and_then(|p| p.ty.as_ref()) {
            let ty = self.resolve(t);
            // `(...args: A) => …`: what `A` is at an instantiation (`rest_param_tuple.rs`).
            let generic = matches!(self.cx.ty.kind(ty), TyKind::Param(_)) && self.is_rest_type(ty);
            if !generic && !crate::collect::sigs::rest_param_type(self.cx, t.span, ty) {
                return self.error_expr(e.span);
            }
        }
        // Against a union of function types, the arrow is typed by one member; the caller
        // converts the closure to the union.
        let members = self.arrow_members(exp, *is_async, params.len());
        let exp = match members.as_slice() {
            [] => exp,
            [one] => Some(*one),
            several => Some(self.member_by_trial(e, several, escaping)),
        };
        let writes = self.arrow_writes(e, exp);
        if writes != Writes::No {
            if let Some(first) = value_first(e) {
                return self.closure_in(&first, exp, escaping);
            }
        }
        // The rest entry of a hidden arrow (`hidden_entry.rs`): its parameters' types.
        let entry = self.take_rest_entry(e.span);
        if entry.is_none() {
            if *is_async {
                if let Some(h) = self.async_arrow_callback(e, exp) {
                    return h;
                }
            } else if let Some(h) = self.declared_member_callback(e, exp) {
                return h;
            }
            if let Some(h) = self.rest_shape_callback(e, exp) {
                return h;
            }
            if let Some(h) = self.frameless_widened_params(e, exp) {
                return h;
            }
        }
        let void_task =
            self.void_task == Some(e.span) && self.is_void_task(params, ret.as_deref(), body);
        if void_task {
            self.void_task = None;
        }
        // The `void` a timer's callback may be declared with is what its promise gives.
        let ret = ret.as_ref().filter(|_| !void_task);
        let (is_async, span) = (*is_async || void_task, e.span);
        let Expected {
            params: exp_params,
            ret: exp_ret,
            throws: exp_throws,
            rest: exp_rest,
        } = self.expected_fn(exp, is_async);
        let rest = match self.packed_rest == Some(span) {
            _ if entry.is_some() => Some(true),
            true => {
                self.packed_rest = None;
                Some(false)
            }
            false => self.closure_rest(params, exp_params.as_deref(), exp_rest),
        };
        let Some(rest) = rest else {
            return self.error_expr(span);
        };
        let declared_err = match throws {
            Some(t) => Some(self.resolve(t)),
            None => exp_throws,
        };
        let untyped = (self.any_callback == Some(span))
            .then(|| self.any_ty())
            .flatten();
        let mut ptys = match &entry {
            Some(tys) => tys.clone(),
            None => self.closure_param_types(params, exp_params.as_deref(), untyped),
        };
        // Like TS, an arrow may take fewer parameters than the function type it is passed as
        // (`xs.map((x) => …)` where `map` passes `(x, i)`): the rest are unnamed and unused.
        let extra: Vec<TyId> = exp_params
            .as_deref()
            .filter(|ps| ps.len() > params.len() && ptys.len() == params.len() && entry.is_none())
            .map_or(vec![], |ps| ps[params.len()..].to_vec());
        ptys.extend(&extra);
        let std_callback = std::mem::take(&mut self.std_callback);
        let promise_callback = std::mem::take(&mut self.promise_callback);
        let rejection = std::mem::take(&mut self.rejection_handler);
        // Trailing parameters with defaults beyond the expected function type's
        // (`apply((x, k = 2) => x * k)`): never passed, so they are locals set to the default.
        let n_params = exp_params
            .as_deref()
            .map(|ps| ps.len())
            .filter(|&n| n < params.len() && params[n..].iter().all(|p| p.default.is_some()))
            .unwrap_or(params.len());
        // Every parameter of a rest entry is a local read from its rest array.
        let n_params = if entry.is_some() { 0 } else { n_params };
        let ret_ty = match ret {
            Some(t) => Some(self.closure_ret_annotation(t, is_async)),
            None => exp_ret
                .map(|r| {
                    if is_async {
                        self.cx.ty.async_result(r)
                    } else {
                        r
                    }
                })
                .filter(|r| !self.cx.ty.has_error(*r)),
        };
        // A context expecting a result that never arrives (the other arm of `c ? stop :
        // async (s) => { … }`, `stop` an `async` function typed `Promise<never>`) leaves the
        // result to the body: one that ends gives `void`, and the arms join as that (#4357).
        let never_ctx = ret.is_none() && ret_ty.is_some_and(|r| self.cx.ty.is_bottom(r));
        let ret_ty = ret_ty.filter(|_| !never_ctx);
        let def = match member {
            Some((_, _, d)) => d,
            None => self.alloc_closure(span),
        };
        let mut frame = Frame::new(FnKind::Closure, ret_ty);
        // A result the context expects to be a tuple with a spread a call is still inferring, or
        // a bare nothing for an option it is (`nothing_result_shape`), or a tuple it is inferring
        // the elements of (`open_tuple_in`).
        let open_ret = exp_ret.filter(|_| ret.is_none() && ret_ty.is_none());
        frame.ret_shape = match open_ret {
            Some(r) if !is_async => (self.nothing_result_shape(body, r))
                .or_else(|| self.cx.tuple_rest_in(r).map(|_| r))
                .or_else(|| self.open_tuple_in(r, 0).then_some(r)),
            Some(r) => Some(self.cx.ty.async_result(r)).filter(|r| self.open_tuple_in(*r, 0)),
            None => None,
        };
        frame.ret_of_arrows = (open_ret.filter(|_| !is_async))
            .filter(|r| !self.cx.ty.has_error_outside_error_types(*r));
        frame.scopes[0].hi = span.hi;
        frame.closure_assigned = self.arrow_scans.closure_assigned(e);
        frame.assign_ends = self.arrow_scans.assignment_ends(e);
        // A future owns everything it uses: async closures always capture by value.
        frame.escaping = escaping || is_async;
        frame.discards_value = ret.is_none() && !is_async && ret_ty == Some(self.cx.ty.unit);
        frame.jsx_out = writes;
        frame.asserted_ret = ret.is_none() && self.asserted_fn == Some(e.span);
        frame.never_end = ret.is_none() && (exp.is_none() || promise_callback || never_ctx);
        frame.never_ctx = never_ctx;
        frame.is_async = is_async;
        frame.return_site.ret_span = ret.filter(|_| !is_async).map(|t| t.span);
        frame.return_site.closure_at = Some(span);
        self.cx.fn_sites.forget_closure_returns(span);
        if let Some(at) = frame.return_site.ret_span {
            self.cx.fn_sites.closure_rets.insert(def, at);
        }
        // Lowered in the same instantiation, so under the same type tests.
        frame.type_guards = self.f.type_guards.clone();
        self.cx.note_written_params(params);
        self.note_context_params(exp, params);
        // A JS API callback returning a number (a comparator) may return any integer. (An `async`
        // one gives a promise.)
        frame.int_returns_number =
            std_callback.is_some() && !is_async && ret_ty == Some(self.cx.ty.f64);
        // A JS API predicate's result is tested like a condition (`xs.filter((n) => n)`).
        frame.truthy_returns =
            std_callback.is_some() && ret.is_none() && ret_ty == Some(self.cx.ty.bool_);
        frame.trap_key = self.trap_key_of(e);
        frame.truthy_any = self.f.trap_answers.contains(&span);
        // What the executor of a `new Promise` throws rejects the promise.
        let open = self.open_executor == Some(span) && self.cx.sites_may_grow();
        frame.any_calls_kept = !self.dyn_fn.forwarding
            && declared_err.is_some_and(|t| self.allows_no_any(t))
            && !(open || exp.is_some_and(|t| self.cx.infers_any_error(t)));
        frame.err_fixed = declared_err.is_some_and(|t| !self.cx.mentions_err_var(t));
        frame.proxy_kept = throws.is_none() && !open && self.keeps_trap_errors(exp, exp_throws);
        frame.refusals_kept = throws.is_some() && self.clause_keeps_refusals(declared_err);
        frame.tdz_kept = declared_err.is_some_and(|t| self.allows_no_reference_error(t));
        let saved = std::mem::replace(&mut self.f, frame);
        self.outer.push(saved);
        if let Some((g, m, _)) = member {
            self.enter_group_member(g, m, span);
        }
        let mut declared = vec![];
        let mut locals = vec![];
        let std_ints: Vec<bool> = (0..params.len())
            .map(|k| {
                std_callback
                    .as_ref()
                    .is_some_and(|m| m.get(k) == Some(&true))
            })
            .collect();
        let unboxed = self.cx.object_impls.views.unboxed;
        let wide = match entry {
            Some(_) => vec![None; params.len()],
            None => self.entry_widened(params, &ptys, exp_params.as_deref(), &std_ints, n_params),
        };
        let args = entry.as_ref().map(|_| self.entry_args(span, &mut declared));
        for (k, (p, ty)) in params.iter().zip(&ptys).enumerate() {
            if args.is_some() {
                locals.push(self.entry_local(p, k, *ty));
                continue;
            }
            if k >= n_params {
                locals.push(self.defaulted_local(p, *ty));
                continue;
            }
            // An index from a std callback is a number in the body.
            let std_int = std_callback
                .as_ref()
                .and_then(|m| m.get(k).copied())
                .unwrap_or(false);
            if let Some(passed) = wide[k] {
                let (l, shadow) = self.widened_param(p, passed, *ty, std_int);
                declared.push(l);
                locals.push(shadow);
                continue;
            }
            let l = self.declare_local_mut(&p.name, *ty, LocalKind::Param, false);
            self.note_readonly_array(l, p.ty.as_deref());
            if rejection && p.ty.is_none() && self.is_plain_error(*ty) {
                self.f.plain_catch.push(l);
            }
            if rejection && self.cx.dynamic(*ty).is_some() {
                self.f.value_catch.push(p.name.span);
            }
            if std_int && p.ty.is_none() && self.cx.ty.is_int(*ty) {
                locals.push(self.number_shadow(l));
            }
            declared.push(l);
        }
        if let Some(exp) = exp {
            self.unboxes_target(unboxed, exp, &ptys);
        }
        for (k, ty) in extra.iter().enumerate() {
            // Not a valid identifier, so the body cannot name it.
            let name = ast::Ident {
                name: format!("#unused{k}"),
                span: Span::new(span.file, span.lo, span.lo),
            };
            let l = self.declare_local_mut(&name, *ty, LocalKind::Param, false);
            declared.push(l);
        }
        // (A list's function has it from around it.)
        if let (true, Some(l)) = (
            writes != Writes::No && self.jsx_row != Some(span),
            declared.last(),
        ) {
            self.bind_output(*l);
        }
        self.rec_predicate(ret.map(|t| &**t));
        self.closure_never_prologue(params, &ptys, &mut locals);
        self.default_prologue(
            params
                .iter()
                .zip(&ptys)
                .take(if entry.is_some() {
                    params.len()
                } else {
                    n_params
                })
                .map(|(p, ty)| {
                    (
                        &p.name,
                        p.default.as_deref(),
                        p.optional,
                        p.ty.as_deref(),
                        *ty,
                    )
                }),
            &mut locals,
        );
        self.flat_names(
            params.iter().map(|p| p.name.name.as_str()),
            &|u| u.of_arrow(params, body),
            &mut locals,
        );
        self.destructure_params(
            params
                .iter()
                .map(|p| (&p.name, p.pattern.as_deref(), p.optional)),
            &mut locals,
        );
        for (t, w) in ptys.iter_mut().zip(&wide) {
            *t = w.unwrap_or(*t);
        }
        // A module constant read in the body runs once the constant is initialized.
        self.cx.fn_value_depth += 1;
        let mut block = match body {
            ast::ArrowBody::Expr(x) if void_task => self.void_task_body(x),
            _ => self.closure_body(body, span, ret.is_none()),
        };
        self.cx.fn_value_depth -= 1;
        block.stmts.splice(0..0, locals);
        let full = ptys.clone();
        let ptys: Vec<TyId> = match args {
            Some(a) => vec![self.local_ty(a)],
            None => (ptys.iter().enumerate())
                .filter(|(k, _)| *k < n_params || *k >= params.len())
                .map(|(_, t)| *t)
                .collect(),
        };
        self.rec_frame_scopes();
        let body_ret = self.f.ret.unwrap_or(self.cx.ty.unit);
        let parent = self.outer.pop().expect("ICE: closure frame");
        self.finish_using_shares();
        let frame = std::mem::replace(&mut self.f, parent);
        self.note_closure(def, &frame);
        if frame.widening_result > 0 {
            (self.cx.widening_values).insert(span, frame.widening_result.saturating_add(1));
        }
        self.finish_trap(&frame);
        // Reads outside the body's statements (an expression body) check at its start, or that of the arm.
        let code = (&mut block.stmts[..], block.value.as_deref_mut());
        let late = (frame.late.checks.clone(), &frame.late.caps);
        let late = self.place_late_checks(late.0, late.1, code, span);
        block.stmts.splice(0..0, late);
        let peers = self.group_peer_lets(&frame, span);
        block.stmts.splice(0..0, peers);
        if is_async {
            // A captured generator is checked once it is known whether the closure stays on
            // its task (`ownership::local_async`).
            self.no_captured_weak(&frame);
        }
        // Allowed while the closure stays on its task (`ownership::local_async`).
        let mutated = mutated_captures(&frame);
        let through = self.mutated_through(&frame);
        let captures = self.capture_modes(&frame, span);
        // A closure that captures no `this` (local 0) lets none escape a constructor (#4298).
        match captures.iter().any(|c| c.outer == LocalId(0)) {
            true => self.cx.this_free_closures.remove(&def),
            false => self.cx.this_free_closures.insert(def),
        };
        let clause = throws.as_ref().map_or(span, |t| t.span);
        // What it throws may check the bodies of the functions it calls, which run when it does.
        self.cx.fn_value_depth += 1;
        // Throwing only a typed proxy's trap errors where the expected type allows none: typed
        // by its body, and converted through the adapter (`proxy_trap_adapt`).
        let adapts = throws.is_none() && !open && self.trap_only_closure(declared_err, exp, &frame);
        let declared_err = declared_err.filter(|_| !adapts);
        if declared_err.is_none() {
            self.provisional_slot(span, &frame.uncaught);
        }
        let err = self.closure_error(def, declared_err, &frame, clause);
        if throws.is_some() {
            if let Some(t) = &mut self.cx.fn_info_mut(def).declared_throws {
                t.written = declared_err;
            }
        }
        self.cx.fn_value_depth -= 1;
        if rest {
            self.cx.fn_sites.rest_closures.insert(def);
        }
        let fn_ty = self.closure_type(ptys.clone(), rest, body_ret, err, is_async);
        // Defaulted parameters past the expected type's: hidden in it (`crate::fn_hiding`), and
        // reached with every argument through its rest entry when one is made.
        let hidden = n_params < params.len() && entry.is_none();
        let entry_ok = hidden
            && !is_async
            && member.is_none()
            && std_callback.is_none()
            && !wide.iter().any(Option::is_some)
            && !params.iter().any(|p| p.rest || p.pattern.is_some());
        let ret = if is_async {
            self.cx.ty.promise(body_ret)
        } else {
            body_ret
        };
        let info = self.cx.fn_info_mut(def);
        info.escaping = escaping || is_async;
        info.assigns_capture = !mutated.is_empty();
        info.mutated_captures = mutated;
        info.mutated_through = through;
        self.finish_closure(Checked {
            def,
            frame,
            block,
            declared,
            ptys,
            ret,
            captures,
            is_async,
            generator: None,
            span,
        });
        if entry.is_some() {
            return self.mk(H::Closure(def), fn_ty, span);
        }
        self.closure_defaults(def, params);
        if hidden {
            let with_entry = entry_ok && self.hidden_entry(e, (def, fn_ty), &full, escaping);
            if !with_entry {
                self.cx.note_hidden(fn_ty, span, Some(def), false);
            }
        }
        self.mk(H::Closure(def), fn_ty, span)
    }

    /// `let p = <default>;` for an arrow parameter that is never passed (see `closure`).
    fn defaulted_local(&mut self, p: &ast::ArrowParam, ty: TyId) -> hir::Stmt {
        let e = p.default.as_ref().expect("ICE: a defaulted parameter");
        // A `T | undefined` parameter whose default the arrow applies itself is a `T` once it
        // is applied (`default_prologue`), unless the default may be `undefined`.
        let inner = crate::body::defaults::without_undefined(self.cx, ty)
            .filter(|_| crate::body::defaults::in_callee(self.cx, e, ty) && !p.optional);
        let (init, ty) = match inner {
            Some(inner) => match self.own_default(e, ty, inner, p.ty.as_deref()) {
                Ok(d) => (d, inner),
                Err(d) => (self.coerce(d, ty), ty),
            },
            None => (self.expr_coerce(e, ty, Want::Move), ty),
        };
        let local = self.declare_local_mut(&p.name, ty, LocalKind::Let, true);
        hir::Stmt {
            kind: S::Let {
                local,
                init: Some(init),
            },
            span: p.name.span,
        }
    }

    /// An async closure that may run on another thread copies its captures when it runs: none
    /// may hold a weak collection.
    fn no_captured_weak(&mut self, frame: &Frame) {
        for c in &frame.captures {
            let l = &frame.locals[c.inner.0 as usize];
            if self.cx.holds_weak(l.ty) {
                let (ty, name, at) = (l.ty, l.name.clone(), l.span);
                self.no_weak_copy(ty, crate::body::GenCopy::Capture(name), at);
            }
        }
    }

    /// A generator function expression captures no generator (nor weak collection).
    pub(super) fn no_captured_generators(&mut self, frame: &Frame) {
        for c in &frame.captures {
            let l = &frame.locals[c.inner.0 as usize];
            let (ty, name, at) = (l.ty, l.name.clone(), l.span);
            self.no_generator_copy(ty, crate::body::GenCopy::Capture(name), at);
        }
    }

    pub(crate) fn alloc_closure(&mut self, span: Span) -> DefId {
        let n = self
            .cx
            .closure_counts
            .entry(self.fn_name.clone())
            .or_insert(0);
        let name = format!("{}::{{closure#{}}}", self.fn_name, n);
        *n += 1;
        // A check after a rollback creates the same closures again (`recheck`).
        let reuse = crate::body::recheck::reuse_closure(self.cx, &name);
        let mut info = fn_placeholder(name, span, span, self.module, FnKind::Closure, None);
        info.generics.names = self.env.params.clone();
        info.generics.bounds = self.bounds.clone();
        info.generics.constraints = self.constraints.clone();
        info.generics
            .bounds
            .resize(info.generics.names.len(), vec![]);
        info.state = BodyState::Done;
        let info = DefInfo::Fn(Box::new(info));
        let def = match reuse {
            Some(d) => {
                self.cx.redefine_closure(d, span, info);
                d
            }
            None => self.cx.alloc_def(span, info),
        };
        self.cx.closure_defs.push(def);
        def
    }

    /// `from_context`: the arrow writes no result type.
    fn closure_body(
        &mut self,
        body: &ast::ArrowBody,
        span: Span,
        from_context: bool,
    ) -> hir::Block {
        match body {
            ast::ArrowBody::Expr(e) => {
                let voided = self.f.ret == Some(self.cx.ty.unit) && void_op(e).is_some();
                let written = self.written_result(e);
                let h = match self.f.ret {
                    _ if written.is_some() => written.expect("ICE: written JSX"),
                    Some(_) if self.f.discards_value => {
                        let h = self.expr_stmt(e);
                        self.note_dropped(h.ty);
                        h
                    }
                    // `(): void => void e` is `e;`, as in TypeScript.
                    Some(_) if voided => self.expr_stmt(void_op(e).unwrap_or(e)),
                    Some(r) => {
                        // A result of `void | undefined` from context takes no length: the `push`
                        // calls in it give nothing, as in an inferred result. (A `void` result
                        // drops whatever the body gives.)
                        let unit = self.cx.ty.unit;
                        if matches!(self.cx.ty.kind(r), TyKind::Option(x, _) if *x == unit) {
                            self.inferred_result(e);
                        }
                        match self.void_body_as_undefined(e, r) {
                            Some(h) => h,
                            None => self.returned(e, r),
                        }
                    }
                    // `() => a` of a constant of widening literals: so is a call's result.
                    None => {
                        // `(s) => log.push(s)` gives nothing: no function's type comes from `push`.
                        self.inferred_result(e);
                        self.forwarded_result(e);
                        let shape = self.result_shape(e);
                        let h = self.expr(e, shape, Want::Move);
                        let h = self.void_read_result(h);
                        self.f.widening_result = self.fresh_depth(e);
                        h
                    }
                };
                let h = match (self.f.ret, self.promise_value(h.ty)) {
                    // An async arrow giving a promise: its result is the promise's value.
                    (None, Some(t)) => {
                        self.f.ret = Some(t);
                        self.inferred_promise_return(h, t)
                    }
                    (None, None) => match self.union_value(h.ty, h.span) {
                        Some(t) => {
                            self.f.ret = Some(t);
                            self.inferred_union_return(h, t)
                        }
                        None => h,
                    },
                    _ => h,
                };
                if self.f.ret.is_none() {
                    self.f.ret = Some(h.ty);
                }
                let hs = h.span;
                let adopt = std::mem::take(&mut self.f.adopt_stmt);
                let kind = if h.ty == self.cx.ty.unit || self.f.discards_value || adopt || voided {
                    S::Expr(h)
                } else {
                    S::Return(Some(h))
                };
                let mut block = hir::Block {
                    stmts: vec![hir::Stmt { kind, span: hs }],
                    value: None,
                    span: e.span,
                };
                self.wrap_adopted(&mut block);
                block
            }
            ast::ArrowBody::Block(b) => {
                let mut stmts = vec![];
                self.stmts_into(&b.stmts, &mut stmts);
                let mut block = hir::Block {
                    stmts,
                    value: None,
                    span: b.span,
                };
                let ret = match self.f.ret {
                    Some(r) => r,
                    None => self.finish_inferred_ret(&mut block),
                };
                self.check_returns(
                    "closure",
                    ret,
                    span,
                    &mut block,
                    from_context,
                    !from_context,
                );
                self.wrap_adopted(&mut block);
                block
            }
        }
    }
}
