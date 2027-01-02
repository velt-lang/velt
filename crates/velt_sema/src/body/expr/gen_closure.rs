//! Generator function expressions (https://veltlang.com/docs/reference/functions/ "Generator function
//! expressions"): `function* (params): Generator<T> { body }` and `async function* (...):
//! AsyncGenerator<T> { body }`, optionally named. Arrows cannot be generators, so this is the
//! one form of `function` expression Velt has; any other is an error asking for an arrow.
//!
//! A generator expression is a closure (`closure.rs`) whose call creates a generator, like a
//! call of a `function*` declaration (hir_encodings.md "Generators"): its `FnDef` has
//! `is_generator` (and `is_async` for an async generator) and captures. It always escapes —
//! the generator outlives the call that creates it — so it captures by value like any escaping
//! closure: each generator shares the captured objects, and a variable assigned after the
//! capture (or by a generator, `crate::moves`) lives in a shared cell that the generators hold
//! (velt_vir async_fn/ctor.rs `take_capture`). The value's type is `(params) => R`, where `R`
//! is the declared result with the body's error type as `E` (`Generator<T, E>`); the call
//! itself never throws. Its parameters are owned, like a generator function's.
//!
//! Not supported: the expression's name inside its body (recursion), type parameters and rest
//! parameters.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::closure::Checked;
use crate::body::{FnCx, Frame, LocalKind};
use crate::defs::FnKind;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `function* (...) { ... }` / `async function* (...) { ... }` as a value; without a written
    /// result type it takes the one of the expected function type `exp`, like an arrow.
    pub(super) fn function_expr(
        &mut self,
        d: &ast::FnDecl,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        self.note_fn_expr_shape(d, span);
        let sig = &d.sig;
        if let (Some(t), false) = (&sig.this_param, sig.is_generator) {
            let this_ty = self.resolve(t);
            return self.this_fn_expr(d, None, this_ty, exp, span);
        }
        if let Some(t) = &sig.this_param {
            let this_ty = self.resolve(t);
            let shown = self.cx.display(this_ty);
            self.cx.error(
                Diagnostic::error(
                    "`this` in a function expression with a `this` parameter is not supported yet",
                    span,
                )
                .with_note(format!(
                    "TypeScript allows this (`this` is the object the function is called on, typed `{shown}`); Velt doesn't yet because a function value has no receiver; take the object as an ordinary parameter, or declare the function (`function f(this: T, ...)`) and call it with `f.call(obj, ...)`"
                )),
            );
            return self.error_expr(span);
        }
        if !sig.is_generator {
            self.cx.error(
                Diagnostic::error("function expressions are not supported", span).with_note(
                    "TypeScript allows this (`function (x) { ... }` as a value); Velt doesn't because arrow functions do the same without their own `this`; write an arrow function: `(x: T): R => { ... }` (a generator is written `function* (...)`)",
                ),
            );
            return self.error_expr(span);
        }
        if !self.gen_closure_sig_ok(sig) {
            return self.error_expr(span);
        }
        // A generator method using `this` (`literal_this.rs`).
        if super::literal_this::fn_takes_this(d) {
            let at = super::literal_this::first_this_fn(d, span);
            if self.method_this_ty(span, at).is_none() {
                return self.error_expr(span);
            }
        }
        // No result type written or expected: the yield type is inferred (`yield_infer`).
        if sig.ret.is_none() && self.expected_gen_result(exp, sig.is_async) == self.cx.ty.unit {
            let declared = sig.throws.as_ref().map(|t| self.resolve_error(t));
            let unit = self.cx.ty.unit;
            return self.gen_closure(d, (unit, unit), exp, declared, true, span);
        }
        let ret = match &sig.ret {
            // The declared result is no site (`throws::generator_sites`).
            Some(t) => {
                let outer = std::mem::replace(&mut self.cx.fn_sites.generator_ret, true);
                let r = self.resolve(t);
                self.cx.fn_sites.generator_ret = outer;
                r
            }
            None => self.expected_gen_result(exp, sig.is_async),
        };
        let Some((t, e, written)) = crate::collect::expr_result_args(self.cx, ret, sig) else {
            return self.error_expr(span);
        };
        let mut declared = sig.throws.as_ref().map(|t| self.resolve_error(t));
        if written {
            declared = self.cx.join_errors(declared, Some(e));
        }
        self.gen_closure(d, (ret, t), exp, declared, false, span)
    }

    /// The types of the parameters after the first `n` of the expected function type `exp`; none
    /// where it has a rest parameter.
    fn params_past(&self, n: usize, exp: Option<TyId>) -> Vec<TyId> {
        match exp.map(|t| self.cx.ty.kind(t)) {
            Some(TyKind::FnPtr {
                params,
                rest: false,
                ..
            }) => params.iter().skip(n).copied().collect(),
            _ => vec![],
        }
    }

    /// The result type of the expected function type `exp` when it is a generator's (`() =>
    /// Generator<T>`), else unit (reported as a missing result type).
    fn expected_gen_result(&self, exp: Option<TyId>, is_async: bool) -> TyId {
        let ret = match exp.map(|t| self.cx.ty.kind(t)) {
            Some(TyKind::FnPtr { ret, .. }) => *ret,
            _ => return self.cx.ty.unit,
        };
        match self.cx.generator_result_kind(ret) {
            // One a call is still inferring (`run<T>(f: () => Iterable<T>)`) comes from the body.
            Some((_, _, a)) if a == is_async && !self.cx.ty.has_error(ret) => ret,
            _ => self.cx.ty.unit,
        }
    }

    /// Type parameters and rest parameters are errors (module docs).
    fn gen_closure_sig_ok(&mut self, sig: &ast::FnSig) -> bool {
        if let Some(g) = sig.generics.first() {
            self.cx.error(
                Diagnostic::error(
                    "a generator function expression cannot have type parameters",
                    g.name.span,
                )
                .with_note("TypeScript allows this; Velt doesn't because a function value has one type; write a generic `function*` declaration and call it"),
            );
            return false;
        }
        if let Some(p) = sig.params.iter().find(|p| p.rest) {
            self.cx.error(
                Diagnostic::error(
                    "a generator function expression cannot have a rest parameter",
                    p.span,
                )
                .with_note("TypeScript allows this; Velt doesn't because calls through a function value pass each argument as written; take an array parameter (`xs: T[]`), or declare a `function*`"),
            );
            return false;
        }
        true
    }

    /// The closure of a generator expression yielding `t` with declared result `ret` and the
    /// declared error type `declared` (`throws`, or `E` in the result); `infer`: neither is
    /// written, and the yield type is inferred from the body (`body::yield_infer`). `exp`: the
    /// function type expected.
    pub(super) fn gen_closure(
        &mut self,
        d: &ast::FnDecl,
        (ret, t): (TyId, TyId),
        exp: Option<TyId>,
        declared: Option<TyId>,
        infer: bool,
        span: Span,
    ) -> hir::Expr {
        let sig = &d.sig;
        let def = self.alloc_closure(span);
        let mut frame = Frame::new(FnKind::Closure, Some(self.cx.ty.unit));
        frame.scopes[0].hi = span.hi;
        frame.escaping = true;
        frame.is_async = sig.is_async;
        frame.yield_ty = Some(t);
        frame.infer_yields = infer.then(Default::default);
        frame.type_guards = self.f.type_guards.clone();
        let n = self.cx.generator_next_ty(ret);
        frame.next_ty = (!self.cx.ty.is_bottom(n)).then_some(n);
        frame.fn_expr_name = Some(sig.name.name.clone()).filter(|n| !n.is_empty());
        let defaults = sig.params.iter().filter_map(|p| p.default.as_deref());
        frame.assign_ends =
            crate::body::assign_ends::assignment_ends(&d.body.stmts, defaults.clone());
        let assigned = crate::body::assigned::assigned_by_closures(&d.body.stmts, defaults);
        frame.closure_assigned = crate::body::closure_assigned::owned(assigned);
        let saved = std::mem::replace(&mut self.f, frame);
        self.outer.push(saved);
        let mut params = vec![];
        let mut ptys = vec![];
        let mut stmts = vec![];
        let aparams: Vec<ast::ArrowParam> = sig.params.iter().map(arrow_param).collect();
        for p in &sig.params {
            let this = self.method_this.filter(|(at, _)| *at == span);
            let ty = match this.filter(|_| ast::is_method_this(&p.name)) {
                Some((_, this)) => this,
                None => self.resolve(&p.ty),
            };
            ptys.push(ty);
        }
        // Where no wrapper can convert what is passed, a parameter of another type takes it and
        // converts where the body starts, as an arrow's does.
        let passed = match exp.map(|t| self.cx.ty.kind(t)) {
            Some(TyKind::FnPtr { params, .. }) if self.detached && self.outer.len() == 1 => {
                Some(params.clone())
            }
            _ => None,
        };
        let n = aparams.len();
        let wide = self.entry_widened(&aparams, &ptys, passed.as_deref(), &[], n);
        for (p, (ty, wide)) in aparams.iter().zip(ptys.iter_mut().zip(wide)) {
            let Some(passed) = wide else {
                params.push(self.declare_local_mut(&p.name, *ty, LocalKind::Param, false));
                continue;
            };
            let (l, shadow) = self.widened_param(p, passed, *ty, false);
            params.push(l);
            stmts.push(shadow);
            *ty = passed;
        }
        // One may take fewer parameters than the function type expected, as an arrow may
        // (`closure.rs`): the rest are unnamed and unused.
        for (k, ty) in self.params_past(ptys.len(), exp).into_iter().enumerate() {
            let name = ast::Ident {
                name: format!("#unused{k}"),
                span: Span::new(span.file, span.lo, span.lo),
            };
            params.push(self.declare_local_mut(&name, ty, LocalKind::Param, false));
            ptys.push(ty);
        }
        self.flat_names(
            sig.params.iter().map(|p| p.name.name.as_str()),
            &|u| {
                u.of_fn(
                    sig.params.iter().filter_map(|p| p.default.as_deref()),
                    &d.body,
                )
            },
            &mut stmts,
        );
        self.destructure_params(
            (sig.params.iter()).map(|p| (&p.name, p.pattern.as_deref(), p.optional)),
            &mut stmts,
        );
        self.cx.fn_value_depth += 1;
        self.stmts_into(&d.body.stmts, &mut stmts);
        self.cx.fn_value_depth -= 1;
        let mut block = hir::Block {
            stmts,
            value: None,
            span: d.body.span,
        };
        let ret = match infer {
            true => {
                let t = self.finish_inferred_yields(&mut block, span);
                self.f.yield_ty = Some(t);
                self.cx.inferred_generator(t, sig.is_async)
            }
            false => ret,
        };
        self.rec_frame_scopes();
        let parent = self.outer.pop().expect("ICE: closure frame");
        self.finish_using_shares();
        let frame = std::mem::replace(&mut self.f, parent);
        self.note_closure(def, &frame);
        self.no_captured_generators(&frame);
        // What it changes as it is stepped: for where it leaves its task (`ownership::local_async`).
        let mutated = super::closure_captures::mutated_captures(&frame);
        let through = self.mutated_through(&frame);
        let captures = self.capture_modes(&frame, span);
        let clause = sig
            .throws
            .as_deref()
            .or(sig.ret.as_ref())
            .map_or(span, |t| t.span);
        // As a closure's (`closure_in`): the functions it calls run when it does.
        self.cx.fn_value_depth += 1;
        let err = self.closure_error(def, declared, &frame, clause);
        self.cx.fn_value_depth -= 1;
        let never = self.cx.ty.never;
        let result = self.cx.with_generator_error(ret, err.unwrap_or(never));
        let fn_ty = self.cx.ty.intern(TyKind::FnPtr {
            params: ptys.clone(),
            ret: result,
            throws: never,
            rest: false,
        });
        let info = self.cx.fn_info_mut(def);
        info.escaping = true;
        info.assigns_capture = !mutated.is_empty();
        info.mutated_captures = mutated;
        info.mutated_through = through;
        let ret = self.cx.with_generator_error(ret, never);
        self.finish_closure(Checked {
            def,
            frame,
            block,
            declared: params,
            ptys,
            ret,
            captures,
            is_async: false,
            generator: Some(sig.is_async),
            span,
        });
        crate::body::defaults::arrow_defaults(self.cx, self.module, def, &aparams, false);
        self.mk(H::Closure(def), fn_ty, span)
    }
}

impl FnCx<'_, '_> {
    /// `name` is not in scope but names an enclosing generator function expression (a
    /// recursive call): reported with the fix. Whether it was.
    pub(super) fn fn_expr_self_ref(&mut self, name: &str, span: Span) -> bool {
        let named = |f: &Frame| f.fn_expr_name.as_deref() == Some(name);
        if !named(&self.f) && !self.outer.iter().any(named) {
            return false;
        }
        self.cx.error(
            Diagnostic::error(
                format!("`{name}` cannot be used inside the generator function expression it names"),
                span,
            )
            .with_note("TypeScript allows this (the name of a function expression is in scope in its body); Velt doesn't because a function value cannot refer to itself; declare the generator with `function* name(...)` and refer to that"),
        );
        true
    }
}

/// A declared parameter as an arrow parameter (for its default, `defaults::arrow_defaults`).
fn arrow_param(p: &ast::Param) -> ast::ArrowParam {
    ast::ArrowParam {
        name: p.name.clone(),
        pattern: p.pattern.clone(),
        ty: Some(Box::new(p.ty.clone())),
        default: p.default.clone(),
        optional: p.optional,
        rest: p.rest,
    }
}
