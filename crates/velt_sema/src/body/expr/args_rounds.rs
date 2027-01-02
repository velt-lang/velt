//! The rounds a call's arguments are checked in (`super::args`): typed ones first, then literals
//! that take a type from the context, then arrows, each binding type parameters for the next.

use velt_common::Span;
use velt_syntax::ast;

use super::args::{as_arrow, want_of, Callable};
use super::iface_adapt::wider;
use super::native_handle_args::CCall;
use super::ops::untyped;
use super::tuple_rest_lit::{holds_literal, tuple_shaped};
use super::widen_fresh::is_fresh;
use crate::body::{FnCx, Want};
use crate::hir::{self, PassMode, TyId, TyKind};
use crate::infer::UntoldSlots;

impl FnCx<'_, '_> {
    /// Check `args` (typed ones first, then context-typed literals, then arrows), binding
    /// type parameters from each; results in parameter order. With `collect`, an iterable
    /// passed for an array parameter is collected (`new Set(gen())`). A slot still unknown when an
    /// argument is checked takes its type from `context` (inferred from the expected result).
    pub(super) fn args_in_rounds(
        &mut self,
        (c, call): (&Callable, Span),
        slots: &mut [Option<TyId>],
        (context, open): (&[Option<TyId>], &UntoldSlots),
        args: &[ast::Expr],
        (collect, system, ret_core, c_fn): (bool, bool, Option<(usize, TyId)>, CCall),
    ) -> Vec<hir::Expr> {
        let order = self.arg_order(c, args, slots);
        // Slots fixed before any argument (explicit type arguments, the receiver's).
        let given: Vec<bool> = slots.iter().map(Option::is_some).collect();
        // A type argument fixed already, or one with a bound, which an argument narrowed from
        // `T | null` must meet as its payload (`checked_copies::inferred_from_arg`).
        let fixed: Vec<bool> = (given.iter().enumerate())
            .map(|(k, &g)| {
                g || c.constraints.get(k).copied().flatten().is_some()
                    || c.bounds.get(k).is_some_and(|b| !b.is_empty())
            })
            .collect();
        self.annotations_before_literals(c, args, slots);
        let mut out: Vec<Option<hir::Expr>> = (0..args.len()).map(|_| None).collect();
        let mut order = std::collections::VecDeque::from(order);
        let mut put_off = vec![];
        while let Some(i) = order.pop_front() {
            let p = &c.params[i];
            let errors = self.open_error_slots(p.ty, slots, &given);
            if untyped(&args[i]) {
                self.number_slot_from_callback(
                    c,
                    p.ty,
                    slots,
                    super::numbers::has_float_lit(&args[i]),
                );
                self.number_slot_from_context(p.ty, slots, context);
            }
            self.class_arg_slots((i, args), c, slots, &given);
            // `{ handler: (rq: Ctx, n: number) => … }` for `Options<S, R>` (`object_arg_infer`).
            // What the expected result gives needs no argument.
            let given_or_said: Vec<Option<TyId>> =
                slots.iter().zip(context).map(|(s, c)| s.or(*c)).collect();
            let later = self.given_later(c, (args, &order), &given_or_said);
            let last = later.is_none() || put_off.contains(&i);
            let fields = last.then_some(c.constraints.as_slice());
            let mut absent =
                self.infer_from_object_members(&args[i], p.ty, (slots, context), fields);
            // `f({ next: () => stop() }, 5)`: the other arguments give the slot first.
            if !absent.is_empty() && !order.is_empty() && !put_off.contains(&i) {
                put_off.push(i);
                order.push_back(i);
                continue;
            }
            // `f({ n: () => 1, one: 5 }, x)`: `x` gives the slot before the literal's field does.
            if let Some(at) = later.filter(|_| !last) {
                if self.field_gives_slot(&args[i], p.ty, &given_or_said) {
                    put_off.push(i);
                    order.insert(at + 1, i);
                    continue;
                }
            }
            absent.extend(self.infer_from_elements(&args[i], p.ty, slots));
            let mut known: Vec<Option<TyId>> =
                slots.iter().zip(context).map(|(s, c)| s.or(*c)).collect();
            self.unsaid_slots(c, (args, i), open, &mut known);
            for k in absent {
                known[k] = known[k].or(Some(self.cx.ty.never));
            }
            // `twice(f, (f, n) => f(n))`, `on(f, { call: (f) => f(1) })`: the arrow's `f` has the
            // wrapper's errors too.
            if takes_wrapped(&args[i]) {
                self.wrapper_errors(c, &mut known, call);
            }
            // A parameter of a type parameter that keeps literal keys (`K extends keyof T`)
            // already fixed by an earlier key: this one adds to it (`"x" | "y"`), as in TS.
            let keys = self
                .literal_slot(p.ty, slots)
                .filter(|&k| !given[k] && c.constraints.get(k).is_some_and(Option::is_some));
            if let Some(k) = keys {
                known[k] = None;
            }
            for k in self.infer_union_error(&args[i], p.ty, &known, slots) {
                known[k] = slots[k];
            }
            self.fix_for_context_sensitive(c, &args[i], p.ty, slots, &mut known);
            // `(rq, a: number) => …` for `(rq, ...args: A) => R`: `A = [number]` (`rest_tuple`).
            self.rest_tuple_slot(&args[i], p.ty, &mut known);
            let owned = p.mode == PassMode::Owned;
            self.arrow_result_core((&args[i], p.ty, owned), ret_core, slots, &mut known);
            let outer = self.cx.type_level.use_site.replace(args[i].span);
            let open = tuple_shaped(&args[i]) && self.cx.has_tuple_rest_field(p.ty);
            let shut = std::mem::replace(&mut self.cx.type_level.open_rest, open);
            let expected = self.cx.subst_known(p.ty, &known);
            let expected = self.cx.open_to_context(p.ty, expected, (slots, context));
            self.cx.type_level.open_rest = shut;
            let expected = self.rest_form_target(c, i, expected, &args[i]);
            self.cx.type_level.use_site = outer;
            let expected = match keys {
                Some(k) => {
                    let mut open = slots.to_vec();
                    open[k] = None;
                    self.constraint_expected(c, &args[i], p.ty, expected, (&known, &open))
                }
                None => self.constraint_expected(c, &args[i], p.ty, expected, (&known, slots)),
            };
            let mut expected = self
                .literal_key_array(c, p.ty, &args[i], slots, expected)
                .unwrap_or(expected);
            let mode = self.callback_mode(&args[i]);
            let arrow = as_arrow(&args[i]);
            let named =
                super::callback::is_name(&args[i]) || crate::own_names::made(&args[i]).is_some();
            // An arrow (or a function's adapter) passed to the JS API (also where `cmp | null` is
            // expected): what its parameters and result are in user code (`closure`,
            // `returns::returned`).
            let declared = self.cx.ty.core(p.ty).unwrap_or(p.ty);
            self.std_callback = match self.cx.ty.kind(declared) {
                // A callback declared to return an integer is the comparator of an `i64[]`
                // (`xs.sort((a, b) => a - b)`, std/prelude/sort.velt): its parameters are the
                // elements, not indexes, and stay integers in the body, so `a - b` is the `i64`
                // the comparator returns, exact past 2^53 where a number is not (#3157).
                TyKind::FnPtr { params, ret, .. } if c.js_api && (arrow.is_some() || named) => {
                    let elements = self.cx.ty.is_int(*ret);
                    Some(
                        params
                            .iter()
                            .map(|t| !elements && self.cx.ty.is_int(*t))
                            .collect(),
                    )
                }
                _ => None,
            };
            let bound_arg = self.callback_bound(c, p.ty, &given);
            let mut site_arg = None;
            if let Some((_, _, hint)) = bound_arg {
                if arrow.is_some() {
                    expected = hint;
                }
            } else if let Some(elem) = self.cx.ty.array_elem(p.ty) {
                let a = super::method_value::strip_parens(&args[i]);
                if matches!(a.kind, ast::ExprKind::Array(_)) {
                    if let Some((_, bound, _)) = self.callback_bound(c, elem, &given) {
                        site_arg = Some((a.span, bound));
                    }
                }
            }
            let adapted = self.callback_adapter(&args[i], expected, mode);
            // `xs.forEach(o.log)`: checked as the arrow it stands for.
            let bound = match adapted {
                None => self.method_value_arg(&args[i], expected),
                Some(_) => None,
            };
            // A closure created for the parameter throws into its site (`throws::fn_flows`).
            let site = self.checked_arg_site(p, args[i].span);
            let outer_target = self.set_target(site);
            let want = want_of(p.mode);
            // An object or array literal holding a tuple for a spread still being inferred
            // (`{ t: ["a", 1] }`): its members' expected types are made as it is checked.
            let lit = open && holds_literal(&args[i]);
            let shut = std::mem::replace(&mut self.cx.type_level.open_rest, lit || shut);
            let handle_at =
                (c_fn != CCall::No && self.is_c_ptr(p.ty)).then_some((args[i].span, c_fn));
            let outer_handle = std::mem::replace(&mut self.c_handle_arg, handle_at);
            // This call's again, after an earlier argument's calls (read by `system_args.rs`).
            self.c_args = c_fn;
            let view = system.then(|| self.system_view_arg(&args[i], p.ty, want));
            let outer_bound = std::mem::replace(&mut self.void_bound_arg, site_arg);
            let h = match (view.flatten(), adapted, bound, arrow) {
                (Some(h), ..) => h,
                (None, Some(h), _, _) => h,
                (None, None, Some((a, fn_ty)), _) => self.bound_closure(&a, fn_ty, Some(owned)),
                (None, None, None, Some(a))
                    if matches!(self.cx.ty.kind(expected), TyKind::FnPtr { .. }) =>
                {
                    self.arrow_arg(a, expected, owned)
                }
                _ => match &super::method_value::strip_parens(&args[i]).kind {
                    // `f(k!)` for a borrowed parameter: `k` stays (`non_null_arg`).
                    ast::ExprKind::NonNull(inner) if want_of(p.mode) == Want::Borrow => {
                        self.non_null_arg(inner, Some(expected), args[i].span)
                    }
                    // A value of a type parameter may be passed as it is (`checked_copies`).
                    _ => {
                        self.param_arg(&args[i], (p.ty, c.ret), (&fixed, context), (expected, want))
                    }
                },
            };
            self.void_bound_arg = outer_bound;
            if let Some((k, bound, _)) = bound_arg {
                if slots[k].is_some_and(|t| self.callback_results_differ(t, h.ty)) {
                    slots[k] = Some(self.common_callback(bound));
                }
            }
            self.c_handle_arg = outer_handle;
            self.cx.type_level.open_rest = shut;
            self.set_target(outer_target);
            self.std_callback = None;
            let h = match collect {
                true => self.collected_arg(h, p.ty),
                false => h,
            };
            // An `undefined` that stands for the parameter's default says nothing of its type.
            let takes = (self.cx.ty.nothing_of(p.ty)).is_some_and(|n| n.has_undefined());
            if p.default.is_some() && !takes && h.ty == self.cx.ty.undefined() {
                self.join_error_slots(errors, slots);
                out[i] = Some(h);
                continue;
            }
            if let Some(k) = keys {
                self.add_literal_key(k, h.ty, slots);
            }
            self.per_use_callback(&args[i], h.ty, p, c.js_numbers);
            let given_ty = self.narrowed_union_ty(&h);
            let candidate = self.widened_candidate(c, &args[i], p.ty, given_ty);
            self.fresh_call |= self.gives_widening(c, &args[i], p.ty);
            self.match_arg(p.ty, candidate, slots);
            self.any_arg_error_slot(p.ty, h.ty, slots);
            self.f32_beside.extend(self.f32_places(&h));
            self.infer_from_generic(p.ty, given_ty, slots);
            self.never_element(p.ty, h.ty, slots);
            let explicit = |k: u32| given.get(k as usize).copied().unwrap_or(true);
            if !matches!(self.cx.ty.kind(p.ty), TyKind::Param(k) if explicit(*k)) {
                self.never_fn_slot(p.ty, h.ty, slots);
            }
            self.join_error_slots(errors, slots);
            out[i] = Some(h);
        }
        for (p, h) in c.params.iter().zip(&out) {
            if let Some(h) = h {
                self.never_promise_slot(p.ty, h.ty, slots);
            }
        }
        out.into_iter()
            .map(|h| h.expect("ICE: arg checked"))
            .collect()
    }

    /// Where in `order` the last argument still to be checked is that can give one of the open
    /// `slots`. Not one that takes a type from the context, as an arrow does whose parameters are
    /// `T`s.
    fn given_later(
        &self,
        c: &Callable,
        (args, order): (&[ast::Expr], &std::collections::VecDeque<usize>),
        slots: &[Option<TyId>],
    ) -> Option<usize> {
        order.iter().rposition(|&j| {
            let mut named = vec![];
            crate::types::collect_params(&self.cx.ty, c.params[j].ty, &mut named);
            named.iter().any(|&k| slots.get(k as usize) == Some(&None))
                && !super::arrow_defaults::context_sensitive(&args[j])
        })
    }

    /// Slots the arguments fixed to a type narrower than the expected result's take the expected
    /// type when the result would not convert otherwise and every argument converts to it:
    /// `const ns: Named[] = wrap(new C())` instantiates `T = Named` (#268). So do those an argument
    /// fixed to a wider one: `page((out: Base) => "x")` as a `Page<Sub>` has `Sub`, which the
    /// function takes too (#8404).
    pub(super) fn prefer_context(
        &mut self,
        c: &Callable,
        slots: &mut [Option<TyId>],
        context: &[Option<TyId>],
        args: &[hir::Expr],
        exp: TyId,
    ) {
        let ret = self.cx.subst_known(c.ret, slots);
        if self.converts_to(ret, exp) {
            return;
        }
        let mut wider = slots.to_vec();
        for (k, (s, ctx)) in slots.iter().zip(context).enumerate() {
            let (Some(at), Some(ct)) = (*s, *ctx) else {
                continue;
            };
            let unbounded = c.bounds.get(k).is_none_or(|b| b.is_empty());
            // An integer slot may become a float one: the arguments are checked below.
            let converts =
                self.converts_to(at, ct) || (self.cx.ty.is_int(at) && self.float_core(ct));
            let takes = converts && unbounded || self.converts_to(ct, at);
            if at != ct && !self.cx.ty.has_error(ct) && takes {
                wider[k] = Some(ct);
            }
        }
        self.take_slots(c, slots, wider, args);
    }

    /// Slots the arguments fixed to a type that is no subtype of the parameter's bound take the
    /// bound, as in TypeScript, when that is a subtype of theirs and every argument converts to it:
    /// of `page<O extends Sub>(f: (out: O) => void)` and a function taking a `Base`, `O` is `Sub`.
    /// `explicit`: the slots whose type argument is written.
    pub(super) fn prefer_bounds(
        &mut self,
        c: &Callable,
        slots: &mut [Option<TyId>],
        explicit: &[(usize, Span)],
        args: &[hir::Expr],
    ) {
        let mut bounded = slots.to_vec();
        for (k, at) in slots.iter().enumerate() {
            let Some(at) = at.filter(|_| !explicit.iter().any(|(e, _)| *e == k)) else {
                continue;
            };
            let class = c.constraints.get(k).copied().flatten();
            let bound = match (class, c.bounds.get(k).map(Vec::as_slice)) {
                (Some(b), None | Some([])) => b,
                (None, Some([b])) => {
                    let (iface, args) = (b.iface, b.args.clone());
                    self.cx.ty.intern(TyKind::Dyn(iface, args))
                }
                _ => continue,
            };
            let bound = self.cx.subst_known(bound, slots);
            if bound != at
                && !self.cx.ty.mentions_param(bound)
                && !self.cx.ty.has_error(bound)
                && self.cx.dynamic(at).is_none()
                && self.is_narrower(bound, at)
                && !self.is_narrower(at, bound)
            {
                bounded[k] = Some(bound);
            }
        }
        self.take_slots(c, slots, bounded, args);
    }

    /// `slots` become `wider` when every argument converts to what the call takes then.
    fn take_slots(
        &mut self,
        c: &Callable,
        slots: &mut [Option<TyId>],
        wider: Vec<Option<TyId>>,
        args: &[hir::Expr],
    ) {
        if wider == slots {
            return;
        }
        for (h, p) in args.iter().zip(&c.params) {
            let target = self.cx.subst_known(p.ty, &wider);
            let number = self.exact_in_number(h.ty) && self.float_core(target);
            if !self.converts_to(h.ty, target)
                && !self.fn_takes(h.ty, target)
                && !number
                && !(is_fresh(h) && self.widens(h.ty, target))
            {
                return;
            }
        }
        slots.copy_from_slice(&wider);
    }

    /// Does a value of type `from` convert to `to` as an argument does, an interface value to one of
    /// an interface it has too?
    fn is_narrower(&mut self, from: TyId, to: TyId) -> bool {
        self.converts_to(from, to) || wider(self.cx, from, to)
    }

    /// Is `from` a function that takes what the function type `to` passes, and gives what it gives?
    fn fn_takes(&mut self, from: TyId, to: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: a, ret: r, ..
            },
            TyKind::FnPtr {
                params: b, ret: s, ..
            },
        ) = (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone())
        else {
            return false;
        };
        self.fn_widens(from, to, true)
            && b.iter().zip(&a).all(|(b, a)| self.is_narrower(*b, *a))
            && (s == self.cx.ty.unit || self.is_narrower(r, s))
    }

    /// Is `t` a float type, or one with `null` (`(number | null)[]` expected from `wrap(1)`: a
    /// JS number argument converts)?
    fn float_core(&self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        self.cx.ty.is_float(t)
    }

    /// An untyped number argument (`0` in `xs.reduce((a, x) => a + x, 0)`) whose parameter is
    /// a still unknown slot `S`: when a callback parameter also has `S` next to a known number
    /// type, `S` is that type (`usize` for a `usize[]`), which is what TS's single `number`
    /// gives; otherwise the literal's default type decides as usual. A `float` literal (`0.0`)
    /// only takes a float type: `shapes.reduce((acc, s) => acc + area(s), 0.0)` must not take
    /// the callback's `i: i64` index for the accumulator.
    fn number_slot_from_callback(
        &mut self,
        c: &Callable,
        pty: TyId,
        slots: &mut [Option<TyId>],
        float: bool,
    ) {
        let TyKind::Param(s) = *self.cx.ty.kind(pty) else {
            return;
        };
        if slots.get(s as usize).is_none_or(|x| x.is_some()) {
            return;
        }
        for q in &c.params {
            let TyKind::FnPtr { params, .. } = self.cx.ty.kind(q.ty).clone() else {
                continue;
            };
            if !params.contains(&pty) {
                continue;
            }
            // An integer the JS API declares (a callback's index) is a number in user code.
            let params: Vec<TyId> = params
                .into_iter()
                .filter(|t| !(c.js_api && self.cx.ty.is_int(*t)))
                .collect();
            let known: Vec<TyId> = params
                .iter()
                .map(|t| self.cx.subst_known(*t, slots))
                .collect();
            let known = known.into_iter().find(|t| {
                *t != pty && self.cx.ty.is_numeric(*t) && (!float || self.cx.ty.is_float(*t))
            });
            if let Some(n) = known {
                slots[s as usize] = Some(n);
                return;
            }
        }
    }

    /// An untyped number argument whose parameter is a still unknown slot `S` that the expected
    /// result fixes to a number type: `S` is that type (`const x: f64 = id(2)` passes `2.0`)
    /// instead of the literal's default.
    fn number_slot_from_context(
        &self,
        pty: TyId,
        slots: &mut [Option<TyId>],
        context: &[Option<TyId>],
    ) {
        let TyKind::Param(s) = *self.cx.ty.kind(pty) else {
            return;
        };
        let s = s as usize;
        if let (Some(None), Some(Some(t))) = (slots.get(s), context.get(s)) {
            if self.cx.ty.is_numeric(*t) {
                slots[s] = Some(*t);
            }
        }
    }
}

/// May `e` be a literal with an arrow whose parameters get their types from the call: an arrow, an
/// object or an array, or a conditional with one (`x ? (f) => f(1) : (f) => f(2)`)?
fn takes_wrapped(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Object(_) | ast::ExprKind::Array(_) => true,
        ast::ExprKind::Paren(x) => takes_wrapped(x),
        ast::ExprKind::Cond { then, els, .. } => takes_wrapped(then) || takes_wrapped(els),
        _ => as_arrow(e).is_some(),
    }
}
