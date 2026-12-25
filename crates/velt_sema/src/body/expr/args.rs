//! Arguments of a call against a (possibly generic) signature, with type-argument inference.
//!
//! Arguments are checked in three rounds: those that carry their own type, then the ones whose
//! type comes from context (untyped number literals, `null`, `[]`), then arrow functions, so
//! `xs.reduce((acc, x) => acc + x, 0)` and `mapAll(xs, (x) => x * 2)` see the type parameters
//! already fixed by the other arguments. Remaining unknown type parameters are taken from the
//! expected result type. HIR args are in parameter order; omitted args use the defaults.

use velt_common::Span;
use velt_syntax::ast;

use super::native_handle_args::CCall;
use super::ops::untyped;
use crate::body::{FnCx, Want};
use crate::defs::{Bound, ParamSig};
use crate::hir::{self, ExprKind as H, PassMode, TyId, TyKind};

/// A callable signature; `Param(i)` in its types are the callee's type parameters ("slots").
#[derive(Clone)]
pub(crate) struct Callable {
    /// For messages: "function `f`", "method `push`".
    pub what: String,
    pub params: Vec<ParamSig>,
    pub ret: TyId,
    pub slot_names: Vec<String>,
    pub bounds: Vec<Vec<Bound>>,
    /// Per slot, a bound that is a type (`Generics::constraints`); empty when none has one.
    pub constraints: Vec<Option<TyId>>,
    /// A `std/` function called from user code: a float argument for a parameter it declares
    /// an integer converts like JS's `ToIntegerOrInfinity` (`xs.slice(0, xs.length / 2)`).
    pub js_numbers: bool,
    /// A method of a SIMD type (`u8x16.load`): with `js_numbers`, a float for a parameter it
    /// declares `usize` (a position or lane index) that is not a whole number from 0 up is out
    /// of range there, not truncated (`numbers::float_position`).
    pub positions: bool,
    /// A function of the JS API (`numbers::is_js_api`): integers it passes to callbacks (an
    /// index) are numbers there.
    pub js_api: bool,
    /// The last parameter is a rest parameter (`...xs: T[]`): the remaining arguments, spreads
    /// included, become one array literal.
    pub rest: bool,
    /// Per slot, its default (`new D(1)` of `class D<T = i64>`: in terms of the slots before
    /// it), used when nothing infers the slot, as in TS; empty when there are none.
    pub defaults: Vec<Option<TyId>>,
}

/// Checked arguments, the instantiated result type and the inferred type arguments.
pub(crate) struct Checked {
    pub args: Vec<hir::Expr>,
    pub ret: TyId,
    pub type_args: Vec<TyId>,
    /// Where defaults that may throw are placed for an async callee (`async_defaults.rs`).
    pub guard: Option<super::async_defaults::Guard>,
    /// The arguments with each spread of a known length replaced by its elements, if there was one.
    pub expanded: Option<Vec<ast::Expr>>,
}

pub(crate) fn want_of(mode: PassMode) -> Want {
    match mode {
        PassMode::Copy | PassMode::Borrow => Want::Borrow,
        PassMode::BorrowMut => Want::BorrowMut,
        PassMode::Owned => Want::Move,
    }
}

/// Does this argument take its type from the parameter (checked in the second round)?
pub(crate) fn deferred(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined) | ast::ExprKind::Arrow { .. } => {
            true
        }
        ast::ExprKind::Array(xs) => xs.is_empty(),
        ast::ExprKind::Paren(x) => deferred(x),
        _ => untyped(e),
    }
}

/// The arrow function in argument `e` (possibly parenthesized).
pub(super) fn as_arrow(e: &ast::Expr) -> Option<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Arrow { .. } => Some(e),
        ast::ExprKind::Paren(x) => as_arrow(x),
        _ => None,
    }
}

impl FnCx<'_, '_> {
    pub(crate) fn check_call(
        &mut self,
        c: &Callable,
        mut slots: Vec<Option<TyId>>,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Checked {
        let collect = std::mem::take(&mut self.collect_iterable_args);
        let weak_key = std::mem::take(&mut self.weak_key_args);
        let system = std::mem::take(&mut self.system_args);
        // Read now: a call among the arguments sets it for its own. Taken: a later call (a
        // method's) never sees this one's.
        let c_fn = std::mem::take(&mut self.c_args);
        let guarded = std::mem::take(&mut self.guard_async_defaults) && self.throwing_default(c);
        let signature_result = self.signature_result_hint.take();
        let receiver = std::mem::take(&mut self.f32_receiver);
        let explicit = std::mem::take(&mut self.explicit_type_spans)
            .filter(|(at, _)| *at == span)
            .map_or_else(Vec::new, |(_, s)| s);
        let Ok(expanded) = self.expand_spreads(c, args, span) else {
            return self.failed_call(c, &slots);
        };
        let args = expanded.as_deref().unwrap_or(args);
        let tupled = self.rest_param_tuple(c, args, &mut slots);
        let packed;
        let args = match tupled
            .as_ref()
            .map_or_else(|| self.pack_rest(c, args), |t| Some((t.clone(), 0..0)))
        {
            Some((p, skip)) if !skip.is_empty() => {
                // The call checked there is still the signature's call of its implementation.
                self.signature_result_hint = signature_result;
                let mut ck = self.check_call_skipping(c, skip, slots, &p, exp, span);
                ck.expanded = expanded;
                return ck;
            }
            Some((p, _)) => {
                packed = p;
                &packed[..]
            }
            None => args,
        };
        // Trailing `void` parameters may be left out, as in TS (a `Promise<void>`'s `resolve()`).
        let min = c
            .params
            .iter()
            .rposition(|p| p.default.is_none() && p.ty != self.cx.ty.unit)
            .map_or(0, |i| i + 1);
        if args.len() < min || args.len() > c.params.len() {
            self.cx.ask_left_out(c.params.len(), args.len());
            self.arg_count_error(&c.what, min, c.params.len(), args.len(), span);
            self.check_args_loose(args);
            return self.failed_call(c, &slots);
        }
        // `f(undefined)` leaves it out as well, where its type takes no `undefined`.
        let refused = |(a, p): (&ast::Expr, &ParamSig)| {
            crate::body::defaults::is_undefined(a) && !self.cx.takes_undefined(p.ty)
        };
        if let Some(i) = args.iter().zip(&c.params).position(refused) {
            self.cx.ask_left_out(c.params.len(), i);
        }
        // The expected result type is a lower-priority inference source, as in TS: it types
        // the arguments of slots no argument has fixed yet (`const y: i32 = id(1)` checks `1`
        // as an `i32`), but the arguments' own types decide the slots. Error types are not
        // inferred from it (the `Promise<T>` an `await` expects may reject with anything).
        let mut context = slots.clone();
        // A bare `T` result expected as `R | undefined`: an arrow may give `T = R`.
        let ret_core = self.ret_core(c, exp);
        // A result expected as `R | undefined` (`topic = createTopic()` into a `Map.get`
        // result) infers from `R` when the callee's result has no nothing of its own.
        let exp = exp.map(|e| match self.cx.ty.core(e) {
            Some(core)
                if self.cx.ty.core(c.ret).is_none()
                    && !matches!(self.cx.ty.kind(c.ret), TyKind::Param(_)) =>
            {
                core
            }
            _ => e,
        });
        if let Some(e) = exp {
            let e = self.cx.ty.without_error_types(e);
            self.cx.match_context(c.ret, e, &mut context);
        }
        let nulls = self.null_args(c, args);
        for (a, p) in args.iter().zip(&c.params) {
            if p.default.is_some() {
                self.optional_slot(a, crate::body::OptionalSlot::Param);
            }
        }
        // A type parameter bounded by a function type (`F extends (x: number) => number`) is
        // that function type: arrows take their parameter types from it, other functions convert
        // to it, and the body calls it as one (`fn_bound_value`; issue #1212).
        for (k, slot) in slots.iter_mut().enumerate() {
            let Some(Some(b)) = c.constraints.get(k) else {
                continue;
            };
            if slot.is_none() && self.cx.exact_fn_bound(*b) {
                *slot = Some(*b);
            }
        }
        let args_before = self.cx.diags.len();
        self.cx.type_level.tuple_rest_miss = None;
        let flags = (collect, system, ret_core, c_fn);
        let checked = self.beside_f32s(&receiver, |s| {
            s.args_in_rounds(c, &mut slots, &context, args, flags)
        });
        self.null_ok.truncate(nulls);
        self.c_args = CCall::No;
        let reported = self.cx.diags.len() > args_before;
        // An argument's `never` (`Promise.reject(e)`, a `never[]`) decides its slot before the
        // expected result does, as in TS (`const q: Promise<unknown> = first(rejected)`, #4362).
        let arg_sites: Vec<super::constraints::ArgSite> = (c.params.iter().zip(&checked))
            .map(|(p, h)| (p.ty, h.ty, h.span))
            .collect();
        if let Some(met) = self.never_slots(&slots, &arg_sites) {
            slots = met;
        }
        if let Some(e) = exp {
            self.prefer_context(c, &mut slots, &context, &checked, e);
            self.cx.match_ty(c.ret, e, &mut slots);
            self.cx.match_through_impl(c.ret, e, &mut slots);
        }
        // An argument that is already an error (reported) leaves its slots unknown: no second
        // error about inferring them. So does one holding an error type when checking the
        // arguments reported one (a callback returning a call that broke a bound); an
        // unreported error placeholder (`{}` checked as a `Record<K, V>`) still asks for them.
        let error = self.cx.ty.error;
        let quiet = checked.iter().any(|h| h.ty == error)
            || (reported
                && slots.iter().any(Option::is_none)
                && checked.iter().any(|h| self.cx.ty.has_error(h.ty)));
        self.default_slots(c, &mut slots, signature_result.filter(|_| !quiet));
        // An explicit type argument is where its slot's bound is checked; then the arguments.
        let typed = explicit.iter().filter_map(|&(k, s)| {
            let t = slots.get(k).copied().flatten()?;
            Some((self.cx.ty.param(k as u32), t, s))
        });
        let typed: Vec<super::constraints::ArgSite> = typed.collect();
        let sites: Vec<_> = (typed.into_iter().chain(arg_sites)).collect();
        self.note_open_fns(c, &checked);
        let type_args = self.solve_slots(c, &slots, quiet, span, &sites);
        self.join_args(c, &type_args, &checked, &receiver);
        let before = self.cx.diags.len();
        let mut hargs = vec![];
        let mut pre = guarded.then(|| self.f.tries.push(vec![])).map(|()| vec![]);
        for (h, p) in checked.into_iter().zip(&c.params) {
            let defaulted = pre.is_some() && self.defaulted_arg(&h, p);
            let h = self.hoist_arg(h, p, (true, defaulted), &mut pre);
            let outer = self.cx.type_level.use_site.replace(h.span);
            let target = self.cx.subst(p.ty, &type_args);
            let target = match args.get(hargs.len()) {
                Some(a) => self.rest_form_target(c, hargs.len(), target, a),
                None => target,
            };
            self.cx.type_level.use_site = outer;
            // Only a parameter the library declares an integer (`slice(start: i64)`), not a
            // type argument the program chose (`push` on an `i64[]`).
            let declared_int = self.cx.ty.is_int(p.ty);
            let h = self.bound_int_arg(h, c.js_numbers && declared_int);
            // A neutral use for the literal-local pre-scan: the JS API takes numbers.
            let h = if c.js_numbers && declared_int && self.cx.ty.is_float(h.ty) {
                if c.positions && p.ty == self.cx.ty.usize {
                    self.float_position(h)
                } else {
                    // A saturating cast: truncates, NaN gives 0, ±Infinity the type's bounds.
                    let span = h.span;
                    self.mk(H::Cast(Box::new(h)), target, span)
                }
            } else {
                h
            };
            let arg_ty = h.ty;
            self.note_undefined_arg(p.default.is_some(), arg_ty, (hargs.len(), span));
            // A cast's value may be its operand's, whose span is not the argument's.
            let at = match args.get(hargs.len()) {
                Some(a) if matches!(a.kind, ast::ExprKind::Cast { .. }) => a.span,
                _ => h.span,
            };
            let site = self.arg_site(p, at);
            self.flow_into(&h, site);
            let outer_target = self.set_target(site);
            // A `NativeHandle<T>` for a C function's `Ptr<T>` (`native_handle_args.rs`).
            let handle_at = (c_fn != CCall::No && self.is_c_ptr(target)).then_some((h.span, c_fn));
            let outer_handle = std::mem::replace(&mut self.c_handle_arg, handle_at);
            // A view for a C or host function's byte buffer (`system_args.rs`), as it is.
            let mut h = if system && self.is_byte_array(target) && self.is_byte_view(h.ty) {
                h
            } else if weak_key && hargs.is_empty() {
                self.per_use_weak_key(&h);
                self.weak_key_coerce(h, target)
            } else if self.cx.sigq.readonly_params.contains(&p.span)
                || ((collect || self.cx.iterable_elem(target).is_some())
                    && self.readonly_copy_elem(&h, target).is_some())
            {
                self.readonly_array_arg(h, target)
            } else {
                let h = match p.default.as_ref() {
                    Some(d) => self.default_where_undefined(h, target, d, &type_args),
                    None => Err(h),
                };
                match h {
                    Ok(h) => h,
                    Err(h) if p.mode != PassMode::Owned => self.object_arg_coerce(h, target),
                    Err(h) => self.coerce(h, target),
                }
            };
            self.c_handle_arg = outer_handle;
            self.set_target(outer_target);
            h = self.routed_param_arg(h);
            if let Some(d) = &p.default {
                h = self.default_on_undefined(h, arg_ty, d, &type_args);
            }
            if p.mode == PassMode::BorrowMut {
                self.use_mutably(&mut h, "modify");
            }
            let h = self.hoist_arg(h, p, (false, defaulted), &mut pre);
            hargs.push(h);
        }
        for p in &c.params[args.len()..] {
            let Some(d) = &p.default else {
                // A left-out `void` parameter (checked by arity).
                hargs.push(self.unit_expr(span));
                continue;
            };
            let d = self.placed_default(d, &type_args, span);
            hargs.push(d);
        }
        self.note_call_args(args, span);
        // A deferred type in the result that the type arguments let reduce is reported here.
        let outer = self.cx.type_level.use_site.replace(span);
        let ret = self.cx.subst(c.ret, &type_args);
        self.cx.type_level.use_site = outer;
        self.instance_context(c, before, &type_args, span);
        let guard = pre.map(|pre| self.default_guard(pre));
        Checked {
            args: hargs,
            ret,
            type_args,
            guard,
            expanded,
        }
    }

    /// `pair(x, n)` of a `<T>(a: T, b: T)` and `[x].concat([n])`, `x` an `f32`, `n` a number: `T` is
    /// a number (`number_reads`). `receiver`: what gives a method's receiver its `f32`s.
    fn join_args(
        &mut self,
        c: &Callable,
        type_args: &[TyId],
        checked: &[hir::Expr],
        receiver: &[Span],
    ) {
        if !type_args.iter().any(|&t| self.may_hold_f32(t)) {
            return;
        }
        let mut places = vec![];
        for (p, h) in c.params.iter().zip(checked) {
            if super::iface_adapt::has_params(self.cx, p.ty) {
                places.push(self.f32_places(h));
            }
        }
        for (p, h) in c.params.iter().zip(checked) {
            let target = self.cx.subst(p.ty, type_args);
            self.join_passed(target, h.ty, receiver, &places);
        }
    }

    /// Is `h` the dynamic `undefined` (`dynamic_nothing`)? The default of an optional dynamic
    /// parameter, and of one whose function applies its default itself (`defaults::in_callee`):
    /// testing a passed argument for `undefined` changes nothing there.
    pub(super) fn is_undefined_lit(&self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::ToDyn { expr, .. } => self.is_undefined_lit(expr),
            H::Lit(hir::Lit::Null) => self.cx.ty.nothing_of(h.ty) == Some(hir::Nothing::Undefined),
            _ => false,
        }
    }

    /// A call whose arguments were reported: no arguments, the result with what is known.
    fn failed_call(&mut self, c: &Callable, slots: &[Option<TyId>]) -> Checked {
        let type_args: Vec<TyId> = slots
            .iter()
            .map(|s| s.unwrap_or(self.cx.ty.error))
            .collect();
        let ret = self.cx.subst(c.ret, &type_args);
        Checked {
            args: vec![],
            ret,
            type_args,
            guard: None,
            expanded: None,
        }
    }

    /// The arguments of a call to a function with a rest parameter: those from the rest
    /// parameter's position on, spreads included, as one array literal (`f(1, ...xs)` passes
    /// `[1, ...xs]`), and the parameters a spread skips (see below). `None` when nothing needs
    /// packing.
    ///
    /// A spread before the rest parameter's position may skip defaulted parameters of a `std/`
    /// function, whose defaults there are identities (`Math.max(...xs)`: `a` and `b` are
    /// `-Infinity`, all of `xs` goes to `rest`). Elsewhere JS would bind `xs[0]` to the first
    /// parameter, which Velt does not do, so it is an error.
    fn pack_rest(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
    ) -> Option<(Vec<ast::Expr>, std::ops::Range<usize>)> {
        let at = c.params.len().checked_sub(1).filter(|_| c.rest)?;
        let spread = args[..at.min(args.len())]
            .iter()
            .position(|a| matches!(a.kind, ast::ExprKind::Spread(_)));
        let mut from = at;
        if let Some(k) = spread {
            if c.js_numbers && c.params[k..at].iter().all(|p| p.default.is_some()) {
                from = k;
            } else {
                self.cx.err(
                    "a spread argument must have a tuple type or fill a rest parameter (`...xs: T[]`)",
                    args[k].span,
                );
            }
        }
        if args.len() <= from {
            return None;
        }
        let rest = &args[from..];
        let span = rest[0].span.to(rest[rest.len() - 1].span);
        // Only a spread written among the arguments: a sole array literal has the pack's span.
        if rest
            .iter()
            .any(|e| matches!(e.kind, ast::ExprKind::Spread(_)))
        {
            self.rest_packs.insert(span);
        }
        let array = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Array(rest.to_vec()),
            span,
        };
        let mut out = args[..from].to_vec();
        out.push(array);
        Some((out, from..at))
    }

    /// A call whose spread skipped the defaulted parameters `skip` (see `pack_rest`): checked
    /// without them, then their defaults are put in place.
    fn check_call_skipping(
        &mut self,
        c: &Callable,
        skip: std::ops::Range<usize>,
        slots: Vec<Option<TyId>>,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Checked {
        let mut params = c.params.clone();
        let skipped: Vec<ParamSig> = params.drain(skip.clone()).collect();
        let packed = Callable {
            what: c.what.clone(),
            params,
            ret: c.ret,
            slot_names: c.slot_names.clone(),
            bounds: c.bounds.clone(),
            constraints: c.constraints.clone(),
            js_numbers: c.js_numbers,
            positions: c.positions,
            js_api: c.js_api,
            rest: false,
            defaults: c.defaults.clone(),
        };
        let mut ck = self.check_call(&packed, slots, args, exp, span);
        if ck.args.is_empty() {
            return ck;
        }
        for (k, p) in skipped.iter().enumerate() {
            let d = p
                .default
                .as_ref()
                .expect("ICE: skipped parameters have defaults");
            let d = self.placed_default(d, &ck.type_args, span);
            ck.args.insert(skip.start + k, d);
        }
        ck
    }

    /// An arrow function passed directly as an argument: non-escaping, unless the parameter
    /// already takes ownership (an intrinsic like `push` that stores it).
    pub(super) fn arrow_arg(&mut self, e: &ast::Expr, expected: TyId, owned: bool) -> hir::Expr {
        self.closure(e, Some(expected), owned)
    }

    /// Check args for errors only (callee unknown / invalid).
    pub(crate) fn check_args_loose(&mut self, args: &[ast::Expr]) {
        for a in args {
            self.expr(a, None, Want::Borrow);
        }
    }

    pub(crate) fn arg_count_error(
        &mut self,
        what: &str,
        min: usize,
        max: usize,
        got: usize,
        span: Span,
    ) {
        let plural = |n: usize| if n == 1 { "argument" } else { "arguments" };
        let were = if got == 1 { "was" } else { "were" };
        let takes = if min == max {
            format!("{min} {}", plural(min))
        } else {
            format!("{min} to {max} arguments")
        };
        self.cx.err(
            format!(
                "{what} takes {takes} but {got} {} {were} supplied",
                plural(got)
            ),
            span,
        );
    }
}
