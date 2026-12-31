//! Type parameters bounded by a type rather than an interface (`T extends Record<string, V>`,
//! `T extends string | number`, `T extends readonly X[]`, `T extends (...a: any[]) => any`):
//! a call's type argument must be assignable to the bound, as TypeScript relates them
//! (`Ctx::satisfies_constraint`). A call that breaks one is an error, so an overloaded call
//! moves on to its next signature as `tsc` does (`signal<T extends Primitive>` then
//! `signal<T extends object>`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use super::object_builtins::strip_parens;
use crate::body::FnCx;
use crate::defs::Bound;
use crate::hir::{LitValue, TyId, TyKind};

/// An argument of a call: its parameter's type, its own type and its span.
pub(super) type ArgSite = (TyId, TyId, Span);

impl FnCx<'_, '_> {
    /// The type an argument holding literals is checked against for a parameter of type `pty`
    /// that mentions slots no argument fixed yet whose type bounds have literal types: `pty`
    /// with those slots replaced by their bounds, so the literals keep their literal types
    /// (`same("a")` of `same<T extends "a" | "b">` infers `"a"`, and so do `t?: T`,
    /// `t: T | null`, `t: T[]` and `o: { k: T }`, as `tsc` does). `expected` otherwise.
    pub(super) fn constraint_expected(
        &mut self,
        c: &Callable,
        arg: &ast::Expr,
        pty: TyId,
        expected: TyId,
        (known, slots): (&[Option<TyId>], &[Option<TyId>]),
    ) -> TyId {
        if c.constraints.iter().all(Option::is_none) {
            return expected;
        }
        // `useK({ kind: a })` of a constant of widening literals: checked against the
        // constraint, which keeps them (`widening_consts`).
        let literal = matches!(
            strip_parens(arg).kind,
            ast::ExprKind::Object(_) | ast::ExprKind::Array(_)
        );
        let widening = literal && !has_literal(arg) && self.holds_widening(arg);
        if !has_literal(arg) && !widening {
            return expected;
        }
        if let Some(t) = self.literal_for_form(c, arg, pty, slots) {
            return t;
        }
        let mut with_bounds = known.to_vec();
        let mut changed = false;
        let mut fixed: Option<Vec<Option<TyId>>> = None;
        for (k, b) in c.constraints.iter().enumerate() {
            let Some(b) = *b else { continue };
            if slots.get(k).is_none_or(Option::is_some) {
                continue;
            }
            // A slot breaking its interface bound is an error type here, as in `solve_slots`
            // (no `keyof string` from `K extends keyof T` once `T extends HasA` failed).
            let fixed = match &fixed {
                Some(f) => f,
                None => fixed.insert(self.unbroken_slots(c, slots)),
            };
            let b = self.cx.subst_known(b, fixed);
            if self.cx.has_literal_member(b) || widening && self.cx.lit_value(b).is_none() {
                with_bounds[k] = Some(b);
                changed = true;
            }
        }
        match changed {
            true => self.cx.subst_known(pty, &with_bounds),
            false => expected,
        }
    }

    /// String or number literal `arg` for a parameter `N` still open, bounded by that type, with a form over
    /// `N` in the signature (`n: N, ...a: N extends "x" ? [] : [number]`): its literal type, what
    /// the form is evaluated at, as in TypeScript.
    fn literal_for_form(
        &mut self,
        c: &Callable,
        arg: &ast::Expr,
        pty: TyId,
        slots: &[Option<TyId>],
    ) -> Option<TyId> {
        let TyKind::Param(k) = *self.cx.ty.kind(pty) else {
            return None;
        };
        let bound = c.constraints.get(k as usize).copied().flatten()?;
        if slots.get(k as usize).is_none_or(Option::is_some) {
            return None;
        }
        let lit = match (
            &super::object_builtins::strip_parens(arg).kind,
            self.cx.ty.kind(bound),
        ) {
            (ast::ExprKind::Lit(ast::Lit::Str(s)), TyKind::Str) => {
                crate::hir::LitValue::Str(s.clone())
            }
            (
                ast::ExprKind::Lit(l @ (ast::Lit::Int { .. } | ast::Lit::Float { .. })),
                TyKind::Float(_),
            ) => {
                let written = ast::SignedLit {
                    lit: l.clone(),
                    negative: false,
                };
                self.cx.lit_value_of(&written, arg.span)?
            }
            _ => return None,
        };
        let mut form = false;
        for t in c.params.iter().map(|p| p.ty).chain([c.ret]) {
            self.cx.ty.visit(t, &mut |x| {
                if let TyKind::Op(crate::hir::TyOp::Inline(_) | crate::hir::TyOp::Alias(_), _) = x {
                    form = true;
                }
            });
        }
        form.then(|| self.cx.lit_type(lit))
    }

    /// An array literal of string literals (`["id", "name"]`) for a parameter `K[]` whose `K`
    /// is still open and bounded by literal keys (`K extends keyof T`): the array of exactly
    /// those keys (`("id" | "name")[]`), so `K` is inferred as them, as in TypeScript, not as
    /// every key of the bound (`expected`, the bound's array). `None` otherwise.
    pub(super) fn literal_key_array(
        &mut self,
        c: &Callable,
        pty: TyId,
        arg: &ast::Expr,
        slots: &[Option<TyId>],
        expected: TyId,
    ) -> Option<TyId> {
        let TyKind::Array(e) = *self.cx.ty.kind(pty) else {
            return None;
        };
        let TyKind::Param(k) = *self.cx.ty.kind(e) else {
            return None;
        };
        let k = k as usize;
        if slots.get(k).is_none_or(Option::is_some)
            || c.constraints.get(k).is_none_or(Option::is_none)
        {
            return None;
        }
        let ast::ExprKind::Array(items) = &super::object_builtins::strip_parens(arg).kind else {
            return None;
        };
        let bound = self.cx.ty.array_elem(expected)?;
        let allowed = self.string_literals(bound)?;
        let mut keys = vec![];
        for it in items {
            let ast::ExprKind::Lit(ast::Lit::Str(s)) = &it.kind else {
                return None;
            };
            if !allowed.iter().any(|a| a == s) {
                return None;
            }
            let t = self.cx.lit_type(crate::hir::LitValue::Str(s.clone()));
            if !keys.contains(&t) {
                keys.push(t);
            }
        }
        let elem = match keys.len() {
            0 => return None,
            1 => keys[0],
            _ => self.cx.union_of(&keys, false, arg.span),
        };
        Some(self.cx.ty.array(elem))
    }

    /// `slots` with each one whose type breaks an interface bound of its slot an error type.
    fn unbroken_slots(&mut self, c: &Callable, slots: &[Option<TyId>]) -> Vec<Option<TyId>> {
        let mut out = slots.to_vec();
        for (k, s) in out.iter_mut().enumerate() {
            let (Some(t), Some(bounds)) = (*s, c.bounds.get(k)) else {
                continue;
            };
            for b in bounds.clone() {
                let b = Bound {
                    iface: b.iface,
                    args: b
                        .args
                        .iter()
                        .map(|a| self.cx.subst_known(*a, slots))
                        .collect(),
                };
                let in_scope = self.bounds.clone();
                if !self.cx.satisfies(t, &b, &in_scope) {
                    *s = Some(self.cx.ty.error);
                    break;
                }
            }
        }
        out
    }

    /// Does `t` implement the interface of slot `k`'s object type bound (`collect::shapes`), a
    /// class through its `get` accessors too?
    fn has_bound_fields(
        &mut self,
        c: &Callable,
        k: usize,
        t: TyId,
        slots: &[Option<TyId>],
    ) -> bool {
        let Some(bounds) = c.bounds.get(k) else {
            return false;
        };
        let Some(b) = bounds
            .iter()
            .find(|b| self.cx.is_object_bound(b.iface))
            .cloned()
        else {
            return false;
        };
        let b = Bound {
            iface: b.iface,
            args: b
                .args
                .iter()
                .map(|a| self.cx.subst_known(*a, slots))
                .collect(),
        };
        let in_scope = self.bounds.clone();
        self.cx.satisfies(t, &b, &in_scope)
    }

    /// Is `t` a string or number literal type, or a union of them?
    fn is_literals(&mut self, t: TyId) -> bool {
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        members.into_iter().all(|m| {
            let value = self.cx.lit_value(m);
            value.is_some_and(|v| !matches!(v, LitValue::Bool(_)))
        })
    }

    /// The slot of `pty` when it is a type parameter an earlier argument fixed to literal types,
    /// to which this one adds its own, as in TypeScript: one that keeps them by what it extends
    /// (`K extends keyof T`, `bound`), or by the literal types the expected result gives it
    /// (`context`: `const s: "a" | "b" = last("a", "b")`). And that type of the expected result.
    pub(super) fn literal_slot(
        &mut self,
        pty: TyId,
        slots: &[Option<TyId>],
        (bound, context): (&[Option<TyId>], &[Option<TyId>]),
    ) -> Option<(usize, Option<TyId>)> {
        let TyKind::Param(k) = *self.cx.ty.kind(pty) else {
            return None;
        };
        let k = k as usize;
        if !self.is_literals((*slots.get(k)?)?) {
            return None;
        }
        let expected = context.get(k).copied().flatten();
        let expected = expected.filter(|t| self.is_literals(*t));
        let kept = expected.is_some() || bound.get(k).is_some_and(Option::is_some);
        kept.then_some((k, expected))
    }

    /// Slot `k` (literal types) with the literal types `t` added.
    pub(super) fn add_literal_key(&mut self, k: usize, t: TyId, slots: &mut [Option<TyId>]) {
        let Some(prev) = slots[k] else { return };
        if prev == t || !self.is_literals(t) {
            return;
        }
        slots[k] = Some(self.cx.union_of(&[prev, t], false, Span::DUMMY));
    }

    /// Report when type argument `t` of slot `k` of `c` breaks the slot's type bound (false),
    /// at the explicit type argument, else the first argument of a parameter `T` (or `t?: T`)
    /// whose own type breaks it (the `"w"` of `swap(p, "x", "w")`), else at the call.
    fn check_constraint(
        &mut self,
        c: &Callable,
        k: usize,
        t: TyId,
        (slots, sites): (&[Option<TyId>], &[ArgSite]),
        name: &str,
        span: Span,
    ) -> bool {
        // A forwarding closure's call passes the target's type parameters on: the two types'
        // bounds were related where the closure was made.
        if self.forward_unbounded.get() {
            return true;
        }
        let Some(bound) = c.constraints.get(k).copied().flatten() else {
            return true;
        };
        let bound = self.cx.subst_known(bound, slots);
        if self.constraint_holds(t, bound)
            || self.has_bound_fields(c, k, t, slots)
            || self.holds_with_defaults(k, bound, sites)
        {
            return true;
        }
        let at = sites.iter().find(|&&(p, a, at)| {
            self.slot_param(p) == Some(k)
                && !self.constraint_holds(a, bound)
                && !self.open_holds(at, bound)
        });
        let (t, span) = at.map_or((t, span), |&(_, a, s)| (a, s));
        self.cx.ask_literals(bound, t, span);
        let tn = self.cx.display(t);
        let bn = self.cx.display(bound);
        self.cx.error(
            Diagnostic::error(
                format!("the type `{tn}` does not satisfy the constraint `{bn}`"),
                span,
            )
            .with_note(format!("required by `{name} extends {bn}` of {}", c.what)),
        );
        false
    }

    /// Is `t` a type parameter whose bound is a class (`T extends A`) that meets `b`? Its
    /// subclasses do as it does.
    fn class_bound_meets(&mut self, t: TyId, b: &Bound) -> bool {
        let TyKind::Param(n) = *self.cx.ty.kind(t) else {
            return false;
        };
        let class = self.constraints.get(n as usize).copied().flatten();
        class.is_some_and(|c| {
            self.cx.class_of(c).is_some() && self.cx.satisfies(c, b, &self.bounds.clone())
        })
    }

    /// Is type argument `k` the type of functions given in the call alone, each of which satisfies
    /// `bound` where a call leaves its parameters with a default out (`with_defaults_open`)?
    fn holds_with_defaults(&mut self, k: usize, bound: TyId, sites: &[ArgSite]) -> bool {
        if self.open_fns.is_empty() {
            return false;
        }
        let given: Vec<Span> = (sites.iter())
            .filter(|&&(p, ..)| self.slot_param(p) == Some(k))
            .map(|&(_, _, at)| at)
            .collect();
        !given.is_empty() && given.into_iter().all(|at| self.open_holds(at, bound))
    }

    /// Does the function given at `at` satisfy `bound` with its defaults left out?
    fn open_holds(&mut self, at: Span, bound: TyId) -> bool {
        let open = self.open_fns.iter().find(|(s, _)| *s == at);
        open.map(|&(_, t)| t)
            .is_some_and(|t| self.constraint_holds(t, bound))
    }

    /// Points the errors from `before` on that the type arguments of a call (at `span`) to `c`
    /// cause outside it (where a deferred type of the signature is written) at the call: a
    /// label and a note with the type arguments, as for an error in the callee's body
    /// (`type_level::instances`).
    pub(super) fn instance_context(
        &mut self,
        c: &Callable,
        before: usize,
        type_args: &[TyId],
        span: Span,
    ) {
        if self.cx.diags.len() == before || type_args.is_empty() {
            return;
        }
        let name = c.what.split('`').nth(1).unwrap_or(&c.what).to_string();
        let list = crate::type_level::instances::type_args_text(self.cx, &c.slot_names, type_args);
        let inside = |s: Span| s.file == span.file && s.lo >= span.lo && s.hi <= span.hi;
        for d in &mut self.cx.diags[before..] {
            if d.labels.first().is_none_or(|l| inside(l.span)) {
                continue;
            }
            d.labels.push(velt_common::Label {
                span,
                message: format!("`{name}` is instantiated here"),
            });
            d.notes
                .push(format!("in `{name}` at this instantiation: {list}"));
        }
    }

    /// Unknown slots are errors (unless `quiet`: an argument's error was reported); check bounds
    /// of the known ones (`sites`: each argument's parameter type, type and span). A slot whose
    /// bound (an interface or a type) is broken is an error type.
    pub(super) fn solve_slots(
        &mut self,
        c: &Callable,
        slots: &[Option<TyId>],
        quiet: bool,
        span: Span,
        sites: &[ArgSite],
    ) -> Vec<TyId> {
        let mut out = vec![];
        let met = self.never_slots(slots, sites);
        let slots = met.as_deref().unwrap_or(slots);
        let result_only = self.result_only_slots(c, slots, span);
        let slots = result_only.as_deref().unwrap_or(slots);
        if !quiet {
            self.report_uninferred(c, slots, span);
        }
        // A broken slot is an error type in the bounds of the later ones too (no `keyof f64`
        // from `K extends keyof T` once `T extends object` failed).
        let mut broken: Option<Vec<Option<TyId>>> = None;
        for (k, &s) in slots.iter().enumerate() {
            let slots = broken.as_deref().unwrap_or(slots);
            let name = c
                .slot_names
                .get(k)
                .cloned()
                .unwrap_or_else(|| format!("T{k}"));
            let Some(t) = s else {
                out.push(self.cx.ty.error);
                continue;
            };
            let t = self.slot_held_to_first(c.ret, k, t);
            if t == self.cx.ty.never {
                out.push(t); // `never` meets every bound
                continue;
            }
            let bounds = c.bounds.get(k).cloned().unwrap_or_default();
            let mut ok = true;
            for b in bounds {
                let declared = b.clone();
                let b = Bound {
                    iface: b.iface,
                    args: b
                        .args
                        .iter()
                        .map(|a| self.cx.subst_known(*a, slots))
                        .collect(),
                };
                let in_scope = self.bounds.clone();
                if !self.cx.satisfies(t, &b, &in_scope) && !self.class_bound_meets(t, &b) {
                    ok = false;
                    // At the first argument (or explicit type argument) of the slot that
                    // breaks the bound, as `tsc` reports `getA(5, "x")` at `5`.
                    let at = sites.iter().find(|&&(p, a, _)| {
                        self.slot_param(p) == Some(k) && !self.cx.satisfies(a, &b, &in_scope)
                    });
                    let (t, span) = at.map_or((t, span), |&(_, a, s)| (a, s));
                    let tn = self.cx.display(t);
                    let bn = match b.args.is_empty() {
                        true => (self.cx.iface(b.iface))
                            .map(|i| i.name.clone())
                            .unwrap_or_default(),
                        false => {
                            let bt = self.cx.ty.intern(TyKind::Dyn(b.iface, b.args.clone()));
                            self.cx.display(bt)
                        }
                    };
                    let mut d = Diagnostic::error(
                        format!("the type `{tn}` does not implement `{bn}`"),
                        span,
                    )
                    .with_note(format!(
                        "required by `{name} extends {}` of {}",
                        self.declared_bound_text(&declared, &c.slot_names),
                        c.what
                    ));
                    if let Some(i) = self
                        .cx
                        .iface(b.iface)
                        .filter(|_| self.cx.field_only.contains_key(&b.iface))
                    {
                        let fields: Vec<String> = i
                            .fields
                            .iter()
                            .map(|f| format!("{}: {}", f.name, self.cx.display(f.ty)))
                            .collect();
                        d = d.with_note(format!(
                            "`{bn}` has only fields: a type satisfies it by having them ({})",
                            fields.join(", ")
                        ));
                    }
                    d = self.ext_bound_notes(d, t, &b);
                    self.cx.error(d);
                }
            }
            // A call breaking a bound is not instantiated (no errors from its body or from the
            // types of its signature).
            match ok && self.check_constraint(c, k, t, (slots, sites), &name, span) {
                true => out.push(t),
                false => {
                    out.push(self.cx.ty.error);
                    let error = self.cx.ty.error;
                    let first = broken.is_none().then(|| slots.to_vec());
                    broken.get_or_insert_with(|| first.unwrap_or_default())[k] = Some(error);
                }
            }
        }
        out
    }

    /// The slots no argument fixed whose argument is a `never` (a browser global's member, a
    /// `throw`), also inside the parameter's type (`T` of `Promise<T>` from
    /// `Promise.reject(e)`, of `T[]` from a `never[]`, #4362): `never`, as `tsc` infers it
    /// (`parent.appendChild(document.createComment(""))`).
    pub(super) fn never_slots(
        &mut self,
        slots: &[Option<TyId>],
        sites: &[ArgSite],
    ) -> Option<Vec<Option<TyId>>> {
        let never = self.cx.ty.never;
        let mut out: Option<Vec<Option<TyId>>> = None;
        let mut found = vec![];
        for &(p, a, _) in sites {
            self.never_at(p, a, &mut found);
        }
        for k in found {
            if slots.get(k) == Some(&None) {
                out.get_or_insert_with(|| slots.to_vec())[k] = Some(never);
            }
        }
        out
    }

    /// The slots of `p` (a parameter's type) where `a` (its argument's type) has `never`, through
    /// promises, arrays, tuples, a generic class's or interface's arguments, a function's result,
    /// a union's members and an optional parameter's type.
    pub(super) fn never_at(&mut self, p: TyId, a: TyId, found: &mut Vec<usize>) {
        if a == self.cx.ty.never {
            found.extend(self.slot_param(p));
            return;
        }
        // An optional parameter's type (`q?: Promise<T>`).
        let p = self.cx.ty.opt_payload(p).unwrap_or(p);
        let pairs: Vec<(TyId, TyId)> = match (self.cx.ty.kind(p), self.cx.ty.kind(a)) {
            (&TyKind::Promise(p, _), &TyKind::Promise(a, _))
            | (&TyKind::Array(p), &TyKind::Array(a))
            // A callback's result (`f: () => Promise<T>`).
            | (&TyKind::FnPtr { ret: p, .. }, &TyKind::FnPtr { ret: a, .. }) => vec![(p, a)],
            (TyKind::Tuple(ps), TyKind::Tuple(as_)) => both(ps, as_),
            (TyKind::Adt(d, ps), TyKind::Adt(e, as_)) | (TyKind::Dyn(d, ps), TyKind::Dyn(e, as_))
                if d == e =>
            {
                both(ps, as_)
            }
            // One member given for a union (`f: (() => Promise<T>) | string`).
            (TyKind::Adt(..), _) => (self.cx.union_members(p).unwrap_or_default())
                .into_iter()
                .map(|m| (m, a))
                .collect(),
            _ => vec![],
        };
        for (p, a) in pairs {
            self.never_at(p, a, found);
        }
    }

    /// The slot of a parameter of type `T` or `T | undefined` (`t?: T`).
    pub(super) fn slot_param(&self, p: TyId) -> Option<usize> {
        let p = self.cx.ty.opt_payload(p).unwrap_or(p);
        match *self.cx.ty.kind(p) {
            TyKind::Param(j) => Some(j as usize),
            _ => None,
        }
    }

    /// Does `t` satisfy type bound `bound`? A type parameter of the function being checked
    /// does through its own type bound; one with only interface bounds is not tested.
    fn constraint_holds(&mut self, t: TyId, bound: TyId) -> bool {
        // Only a function bound: a call through it adapts the result. A field
        // typed as a void function would need a conversion of its own.
        let bound = self
            .void_bound_result(bound, super::fn_bounds::CallbackResult::Any)
            .unwrap_or(bound);
        let inner = self.cx.ty.opt_payload(t).unwrap_or(t);
        if let TyKind::Param(n) = *self.cx.ty.kind(inner) {
            match self.constraints.get(n as usize).copied().flatten() {
                Some(own) => {
                    let args: Vec<TyId> = (0..=n)
                        .map(|i| match i == n {
                            true => own,
                            false => self.cx.ty.param(i),
                        })
                        .collect();
                    let t = self.cx.subst(t, &args);
                    return self.cx.has_type_params(t) || self.cx.satisfies_constraint(t, bound);
                }
                None if self.bounds.get(n as usize).is_some_and(|b| !b.is_empty()) => {
                    // A `K extends object` is no `T extends string | number`: an overload of such
                    // a signature is not the one a call takes.
                    return !(self.primitives_only(bound) && self.object_params().contains(&n));
                }
                None => {}
            }
        }
        // A tuple with a spread passed on from a generic body (`[number, ...C]`, #943): its
        // fixed elements as a tuple, and its part as itself (a type parameter through its own
        // bound), each satisfy the bound.
        if let Some((before, part, after)) = self.cx.tuple_rest_parts(inner) {
            let fixed: Vec<TyId> = before.into_iter().chain(after).collect();
            let fixed = self.cx.ty.intern(TyKind::Tuple(fixed));
            return self.cx.satisfies_constraint(fixed, bound)
                && self.constraint_holds(part, bound);
        }
        self.cx.satisfies_constraint(t, bound)
    }

    /// Is `t` a primitive type, or a union of them only (`string | number | null`)?
    fn primitives_only(&mut self, t: TyId) -> bool {
        let t = self.cx.ty.opt_payload(t).unwrap_or(t);
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        members.into_iter().all(|m| {
            self.cx.lit_value(m).is_some()
                || matches!(
                    self.cx.ty.kind(m),
                    TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Symbol
                )
        })
    }

    /// Are `a` and `b` one type under this function's type-parameter bounds: deferred
    /// intersections that differ only in repeated parts or in `object` parts a `T extends
    /// object` part makes redundant (`T & object` is `T` there)?
    pub(crate) fn same_under_bounds(&mut self, a: TyId, b: TyId) -> bool {
        if !self.cx.mentions_op(a) && !self.cx.mentions_op(b) {
            return false;
        }
        let objects = self.object_params();
        let fa = self.cx.bounded_form(a, &objects, 0);
        let fb = self.cx.bounded_form(b, &objects, 0);
        fa == fb || self.cx.canon(fa) == self.cx.canon(fb)
    }

    /// The type parameters of this function whose values are objects (`T extends object`).
    pub(crate) fn object_params(&mut self) -> Vec<u32> {
        let Some(defs) = self.cx.any else {
            return vec![];
        };
        let b = crate::defs::Bound {
            iface: defs.object,
            args: vec![],
        };
        let bounds = self.bounds.clone();
        (0..bounds.len() as u32)
            .filter(|&n| {
                let p = self.cx.ty.param(n);
                self.cx.satisfies(p, &b, &bounds)
            })
            .collect()
    }

    /// Bound `b` as declared, its type parameters by name (`Comparable<T>`).
    fn declared_bound_text(&mut self, b: &Bound, names: &[String]) -> String {
        let bt = self.cx.ty.intern(TyKind::Dyn(b.iface, b.args.clone()));
        let saved = std::mem::replace(&mut self.cx.display_params, names.to_vec());
        let text = self.cx.display(bt);
        self.cx.display_params = saved;
        text
    }

    /// A note for type `t` failing bound `b`: the arguments with which `t` implements the
    /// interface instead.
    fn ext_bound_notes(&mut self, mut d: Diagnostic, t: TyId, b: &Bound) -> Diagnostic {
        if !b.args.is_empty() {
            if let Some(args) = self.cx.impl_args(t, b.iface).filter(|a| *a != b.args) {
                let have = self.cx.ty.intern(TyKind::Dyn(b.iface, args));
                let want = self.cx.ty.intern(TyKind::Dyn(b.iface, b.args.clone()));
                let (tn, hn, wn) = (
                    self.cx.display(t),
                    self.cx.display(have),
                    self.cx.display(want),
                );
                d = d.with_note(format!("`{tn}` implements `{hn}`, not `{wn}`"));
            }
        }
        d
    }
}

/// Does `e` hold a literal (`"a"`, `["a"]`, `{ k: "a" }`)?
fn has_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Array(xs) => xs.iter().any(has_literal),
        // Number literals (also negated, `literal_of`).
        ast::ExprKind::NumArray(_) => true,
        ast::ExprKind::Object(ps) => ps.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(_, v) => has_literal(v),
            _ => false,
        }),
        ast::ExprKind::Paren(inner) => has_literal(inner),
        _ => crate::body::narrow::literal_of(e).is_some(),
    }
}

impl FnCx<'_, '_> {
    /// The slots of `c` that no parameter mentions, so only the result does (`function u<T>():
    /// T[]`), and that nothing fixed (no expected type, no type argument): what TypeScript
    /// infers for them, the default, then the constraint, then `unknown` (#4013;
    /// `nothing_inferred`). `None` when there is none to fill.
    fn result_only_slots(
        &mut self,
        c: &Callable,
        slots: &[Option<TyId>],
        span: Span,
    ) -> Option<Vec<Option<TyId>>> {
        // A JSON decoder's type is what the data is checked against: it is written (`uninferred_note`).
        if c.what == "method `json`" || c.what == "`JSON.parse`" {
            return None;
        }
        let mut named = vec![];
        for p in &c.params {
            crate::types::collect_params(&self.cx.ty, p.ty, &mut named);
        }
        let open: Vec<usize> = (0..slots.len())
            .filter(|&k| slots[k].is_none() && !named.contains(&(k as u32)))
            .collect();
        if open.is_empty() {
            return None;
        }
        let mut out = slots.to_vec();
        for k in open {
            if let Some(t) = self.nothing_inferred(c, k, &out, span) {
                out[k] = Some(t);
            }
        }
        Some(out)
    }
}

/// The types of `ps` and `as_` that go together (none for lists of two lengths).
fn both(ps: &[TyId], as_: &[TyId]) -> Vec<(TyId, TyId)> {
    match ps.len() == as_.len() {
        true => ps.iter().copied().zip(as_.iter().copied()).collect(),
        false => vec![],
    }
}
