//! The ternary operator `c ? a : b`: each branch checked under the narrowing its condition
//! gives, then the two unified (a common type, else their union, as in TypeScript).

use velt_common::Span;
use velt_syntax::ast;

use super::ops::untyped;
use super::promise_new::makes_promise;
use super::widening_consts::plain_str;
use crate::body::narrow::{nothing_word, only_nothings};
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId};

impl FnCx<'_, '_> {
    pub(crate) fn ternary(
        &mut self,
        cond: &ast::Expr,
        then: &ast::Expr,
        els: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let soft = self.soft_cond.take() == Some(span) && exp.is_some();
        let (when_true, when_false) = self.narrowing(cond);
        let c = self.cond(cond);
        let exp = exp.or_else(|| self.nothings_conditional_ty(then, els));
        // An argument whose parameter is a type still being inferred says nothing either.
        let inferred = exp == Some(self.cx.ty.error);
        let exp = match exp.is_none() || inferred {
            true => {
                (self.differing_branches((then, els), [&when_true, &when_false], span, inferred))
                    .or(exp)
            }
            false => exp,
        };
        let outer = exp;
        // The branch a condition constant while compiling never takes (`dead_code.rs`).
        let known = crate::body::dead_code::const_bool(cond);
        let branch = |s: &mut Self,
                      e: &ast::Expr,
                      narrow: &[crate::body::narrow::Fact],
                      hint: Option<TyId>| {
            s.push_scope();
            narrow.iter().for_each(|f| s.narrow(f));
            // `` `a` `` kept as its literal is checked as `"a"`.
            let lit = hint.and(plain_str(e)).map(|t| ast::Expr {
                kind: ast::ExprKind::Lit(ast::Lit::Str(t.to_string())),
                ..e.clone()
            });
            // Only the other branch's type is expected of a conditional in this one.
            let inner = super::object_builtins::strip_parens(e);
            let from_branch = soft || (outer.is_none() && hint.is_some());
            let nested = from_branch && matches!(inner.kind, ast::ExprKind::Cond { .. });
            s.soft_cond = nested.then_some(inner.span);
            let dead = known.is_some_and(|k| std::ptr::eq(e, if k { els } else { then }));
            let h = s.dead_if(dead, |s| {
                s.expr(lit.as_ref().unwrap_or(e), hint, Want::Move)
            });
            // A local the condition narrowed to some members of its union converts to the
            // expected type as those members, which only holds here (`s ? s : "c"` with
            // `s: "" | "a" | "b"` against `"a" | "b" | "c"`, #3370).
            let h = match outer {
                // Each branch converts to a C function pointer on its own (`c ? up : down`
                // where a `CFunction<F>` is expected), as each is checked against it in TS.
                Some(t) if h.ty != t && s.cx.c_fn_pointee(t).is_some() => {
                    s.try_coerce(h.clone(), t).unwrap_or(h)
                }
                Some(t) if !narrow.is_empty() && h.ty != t => {
                    s.try_coerce(h.clone(), t).unwrap_or(h)
                }
                _ => h,
            };
            s.pop_scope();
            h
        };
        let open = exp.is_none_or(|t| self.cx.ty.has_error(t));
        let late = |e: &ast::Expr| {
            untyped(e)
                || only_nothings(e)
                || super::nothing_slot::is_asserted_nothing(e)
                // `[]` says nothing of its elements either: `c ? [] : [1]` is `c ? [1] : []`.
                || open && only_empty_arrays(e)
        };
        // `c ? ("a" as const) : ("b" as const)`, or `c ? "a" : "b"` initializing a `const`:
        // each arm its own literal (below).
        let plain = self.kept_plain_arms;
        let const_arms = exp.is_none()
            && self.kept_arms.take() == Some(span)
            && kept_arm(then, plain)
            && kept_arm(els, plain);
        let before = self.narrow_state();
        // One has fields from a spread that the other's type lacks (`spread_lost.rs`).
        let mut apart = false;
        // Two literals were asked for already (`differing_branches`).
        let ask = open && !(super::is_object_literal(then) && super::is_object_literal(els));
        let (t, f) = if const_arms {
            let hint = self.as_const_literal(then);
            self.kept_arms = Some(super::object_builtins::strip_parens(then).span);
            let t = branch(self, then, &when_true, hint);
            let after = self.narrow_state();
            self.restore_narrowing(&before);
            let hint = self.as_const_literal(els);
            self.kept_arms = Some(super::object_builtins::strip_parens(els).span);
            let f = branch(self, els, &when_false, hint);
            self.kept_arms = None;
            self.meet_narrowing(&after);
            (t, f)
        } else if late(then) && !late(els) {
            let f = branch(self, els, &when_false, exp);
            let after = self.narrow_state();
            self.restore_narrowing(&before);
            apart = ask && self.branches_apart((then, &when_true), (els, &when_false, f.ty), span);
            let h = if apart {
                None
            } else {
                self.second_hint(exp, &f, then)
            };
            let before = self.f32_places(&f);
            let t = self.beside_f32s(&before, |s| branch(s, then, &when_true, h));
            self.meet_narrowing(&after);
            (t, f)
        } else {
            let t = branch(self, then, &when_true, exp);
            let after = self.narrow_state();
            self.restore_narrowing(&before);
            apart = ask && self.branches_apart((els, &when_false), (then, &when_true, t.ty), span);
            let h = if apart {
                None
            } else {
                self.second_hint(exp, &t, els)
            };
            let before = self.f32_places(&t);
            let f = self.beside_f32s(&before, |s| branch(s, els, &when_false, h));
            self.meet_narrowing(&after);
            // Each is a member of the union expected.
            apart |= exp.is_some_and(|e| self.members_apart((e, span), (then, t.ty), (els, f.ty)));
            (t, f)
        };
        // A declaration's `c ? ("a" as const) : ("b" as const)`, and a `const`'s `c ? "a" :
        // "b"`, keep their literals (`"a" | "b"`), as in TypeScript, where other branches of
        // literal types widen (#2655, #2686).
        let kept = const_arms
            && self.string_literals(t.ty).is_some()
            && self.string_literals(f.ty).is_some();
        // `a ? n : b ? s : 0`: the inner one is a `string | number`, though `n` is a number.
        let exp = exp.filter(|&e| !soft || (self.arm_converts(&t, e) && self.arm_converts(&f, e)));
        let (t, f) = match exp {
            None => self.number_branches(t, f, then, els),
            Some(_) => (t, f),
        };
        let lazy = self.lazy_arms([(&t, then), (&f, els)]);
        if lazy {
            self.note_lazy_key([&t, &f], span);
        }
        let (t, f, ty) = match (kept, self.any_arms(t, f, (then, els))) {
            (_, (t, f, Some(any))) => (t, f, any),
            (true, (t, f, None)) if t.ty != f.ty => {
                let u = self.cx.union_of(&[t.ty, f.ty], false, span);
                (self.coerce(t, u), self.coerce(f, u), u)
            }
            (_, (t, f, None)) if apart && self.both_known(t.ty, f.ty) => {
                self.union_join(t, f, span)
            }
            (_, (t, f, None)) => self.unify_branches(t, f, exp),
        };
        // `const name = short ? shorts[key] : key`: a `string` where one is needed.
        if lazy {
            self.note_lazy_read(span, ty);
        }
        let kind = H::If {
            cond: Box::new(c),
            then: Box::new(t),
            els: Box::new(f),
        };
        self.mk(kind, ty, span)
    }

    /// Are `a` and `b` two types, each of a value?
    pub(super) fn both_known(&self, a: TyId, b: TyId) -> bool {
        let ty = &self.cx.ty;
        let known = |t: TyId| t != ty.error && t != ty.unit && !ty.is_bottom(t);
        a != b && known(a) && known(b)
    }

    /// Does `h` convert to `t`?
    fn arm_converts(&mut self, h: &hir::Expr, t: TyId) -> bool {
        h.ty == t || self.try_coerce(h.clone(), t).is_ok()
    }

    /// A conditional with an `any` arm is an `any`, as TypeScript types it (`string | any`),
    /// whatever its context expects: `c ? "u" : o.name`, `s += c ? "q" : a.v`, `id(c ? 0 : a.v)`.
    /// An arm checked against the expected type comes back converted (`AnyTo`) and is taken as
    /// the `any` it converts; the other arm is boxed. The context then takes the `any` as it
    /// takes one written alone, so a value of another type (`undefined`, a number for a string)
    /// is what `+=`, `+` or a type parameter make of it rather than a stop. The arms, and the
    /// `any` when there is such an arm (`None`: the arms as they came).
    fn any_arms(
        &mut self,
        t: hir::Expr,
        f: hir::Expr,
        (then, els): (&ast::Expr, &ast::Expr),
    ) -> (hir::Expr, hir::Expr, Option<TyId>) {
        let (t, f) = (self.unconverted_any(t, then), self.unconverted_any(f, els));
        let any = match (self.is_any(t.ty), self.is_any(f.ty)) {
            (true, _) => t.ty,
            (_, true) => f.ty,
            _ => return (t, f, None),
        };
        // An overloaded function's result, which remembers its type, beside a value of another.
        let any = match self.cx.ty.overload_first(any) {
            Some(first) if ![t.ty, f.ty].iter().all(|&a| a == any || a == first) => {
                self.cx.ty.without_fallbacks(any, false)
            }
            _ => any,
        };
        if t.ty == f.ty {
            return (t, f, Some(any));
        }
        let (t, f) = (self.coerce(t, any), self.coerce(f, any));
        (t, f, Some(any))
    }

    /// The `any` an arm `h` converts to the expected type (`AnyTo(x)` with `x` an `any`), unless
    /// the arm is written as a conversion (`a.v as string`); else `h` itself.
    pub(in crate::body) fn unconverted_any(&self, h: hir::Expr, e: &ast::Expr) -> hir::Expr {
        if matches!(
            super::object_builtins::strip_parens(e).kind,
            ast::ExprKind::Cast { .. }
        ) {
            return h;
        }
        match h.kind {
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyTo),
                mut args,
            } if args.len() == 1 && self.is_any(args[0].ty) => args
                .pop()
                .unwrap_or_else(|| unreachable!("ICE: AnyTo of one operand without it")),
            kind => hir::Expr { kind, ..h },
        }
    }

    /// `const kind = c ? ("a" as const) : ("b" as const)` (or, for a `const`, `c ? "a" : "b"`):
    /// the declaration of `simple_decl`, its conditional keeping the arms' literals (`"a" |
    /// "b"`) as TypeScript does (#2655, #2686).
    /// Elsewhere (an object literal's value, an array element) such a conditional widens to
    /// `string`, so a value holding it still fits a `string` field.
    pub(crate) fn decl_keeping_arms(
        &mut self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        ann: Option<TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let init = v.init.as_ref().map(super::object_builtins::strip_parens);
        let cond = init.filter(|e| matches!(e.kind, ast::ExprKind::Cond { .. }));
        let outer = std::mem::replace(&mut self.kept_arms, cond.map(|e| e.span));
        let keep = v.kind == ast::VarKind::Const;
        let plain = std::mem::replace(&mut self.kept_plain_arms, keep);
        self.simple_decl(v, name, ann, span, out);
        (self.kept_arms, self.kept_plain_arms) = (outer, plain);
        self.note_widening_const(v, name);
        // `const el = document.body` (`never_write.rs`).
        self.note_browser_local(v, name);
    }

    /// The literal type of an arm written `"a" as const`, or `"a"` (`None` for a nested
    /// conditional, which gives its own arms theirs).
    fn as_const_literal(&mut self, e: &ast::Expr) -> Option<TyId> {
        match &e.kind {
            ast::ExprKind::Paren(inner) => self.as_const_literal(inner),
            _ if plain_str(e).is_some() => {
                let s = plain_str(e).unwrap_or_default().to_string();
                Some(self.cx.lit_type(hir::LitValue::Str(s)))
            }
            ast::ExprKind::Cast { expr, .. } => {
                match &super::object_builtins::strip_parens(expr).kind {
                    ast::ExprKind::Lit(ast::Lit::Str(s)) => {
                        Some(self.cx.lit_type(hir::LitValue::Str(s.clone())))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Branches with no expected type where one is an unannotated integer (`s ? s : 5`, and
    /// `s || 5` / `n || 7`, which are checked as such a conditional): the integer is a `number`,
    /// as in TypeScript, unless the other branch is an integer variable (`c ? 0 : k`, #1527).
    /// An integer literal type in the other branch (`n` narrowed to `1`) is a `number` too, so
    /// the conditional is one and `/` divides as JavaScript does (#3370).
    fn number_branches(
        &mut self,
        t: hir::Expr,
        f: hir::Expr,
        then: &ast::Expr,
        els: &ast::Expr,
    ) -> (hir::Expr, hir::Expr) {
        let int_lit = |s: &Self, h: &hir::Expr, e: &ast::Expr| {
            untyped(e)
                && (s.cx.ty.is_int(h.ty)
                    || matches!(s.cx.lit_value(h.ty), Some(hir::LitValue::Int(..))))
        };
        let (lt, lf) = (int_lit(self, &t, then), int_lit(self, &f, els));
        if lt == lf {
            return (t, f);
        }
        let f64 = self.cx.ty.f64;
        let other = if lt { &f } else { &t };
        if self.cx.ty.is_int(other.ty) {
            // An integer variable keeps the literal an integer.
            return (t, f);
        }
        let other_int_lit = matches!(self.cx.lit_value(other.ty), Some(hir::LitValue::Int(..)));
        let widen = |s: &mut Self, h: hir::Expr, lit: bool| match lit {
            true if s.cx.lit_value(h.ty).is_some() => s.int_literal_as_number(h),
            true => s.coerce(h, f64),
            false if other_int_lit => s.int_literal_as_number(h),
            false => h,
        };
        let t = widen(self, t, lt);
        let f = widen(self, f, lf);
        (t, f)
    }

    /// Expected type of the second-checked branch: the context's, else the first branch's
    /// (made nullable when the second branch is `null`).
    fn second_hint(
        &mut self,
        exp: Option<TyId>,
        first: &hir::Expr,
        second: &ast::Expr,
    ) -> Option<TyId> {
        if let Some(e) = exp.filter(|e| !self.cx.ty.has_error(*e)) {
            // An integer the context prefers is a hint a `number` branch need not meet (an
            // index: `xs[k]` with `k: number` is checked at run time): an untyped number in the
            // other branch takes the `number` too (`xs[k === 0 ? 0 : k]`, #1527).
            let ty = &self.cx.ty;
            if ty.is_int(e) && ty.is_float(first.ty) && untyped(second) {
                return Some(first.ty);
            }
            return exp;
        }
        // A `Promise<never>` says nothing about the other branch's value (`promise_array`).
        // Nor do promises in a container (`c ? [p] : [Promise.reject(e)]`): the branches join
        // place by place once both are checked (`unify_branches`), as array elements do.
        if self.cx.ty.is_bottom(first.ty)
            || self.never_valued(first.ty)
            || self.promise_container(first.ty)
        {
            return exp;
        }
        if let Some(n) = written_nothings(second) {
            match self.cx.ty.nothing_of(first.ty) {
                None => return Some(self.cx.ty.option_of(first.ty, n)),
                // `c ? undefined : x` against a `T | null` (or the reverse): both nothings
                // (#1218).
                Some(m) if !n.within(m) => {
                    let core = self.cx.ty.core(first.ty).unwrap_or(first.ty);
                    return Some(self.cx.ty.option_of(core, m.join(n)));
                }
                Some(_) => {}
            }
        }
        Some(first.ty)
    }

    /// What is expected of `e`, returned from an async function of result `ret`, where that is the
    /// value or a promise of it: a promise made on the spot (`return new Promise((r) => …)`), and a
    /// conditional with a promise in one branch and a value in another (`hit ? hit.value : load(k)`).
    /// The promise rejects with what any of them does.
    pub(super) fn value_or_promise(&mut self, e: &ast::Expr, ret: TyId) -> Option<TyId> {
        if self.cx.dynamic(ret).is_some() || self.cx.ty.has_error(ret) {
            return None;
        }
        let mut found = makes_promise(e);
        let made = found;
        let inner = super::object_builtins::strip_parens(e);
        let asks = matches!(&inner.kind, ast::ExprKind::Cond { then, els, .. }
            if may_be_promise(then) || may_be_promise(els));
        let mut error = None;
        // Each `new Promise(…)`: its type comes from here, its error from its site.
        let mut sites = vec![];
        let rest = without_new(e, &mut sites);
        for at in sites {
            let own = self.cx.promise_site(ret, at, self.module);
            let own = self.cx.ty.promise_error(own);
            error = self.cx.join_errors(error, own);
        }
        if let Some(ty) = asks.then(|| self.trial_type(&rest)).flatten() {
            let core = self.cx.ty.core(ty).unwrap_or(ty);
            let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
            let promises = (members.iter()).filter_map(|m| self.cx.ty.promise_error(*m));
            let promises: Vec<TyId> = promises.collect();
            if made || promises.len() < members.len() || core != ty {
                found |= !promises.is_empty();
                for own in promises {
                    error = self.cx.join_errors(error, Some(own));
                }
            }
        }
        if !found {
            return None;
        }
        let error = error.unwrap_or(self.cx.ty.never);
        let promise = self.cx.ty.promise_rejecting(ret, error);
        Some(self.cx.union_of(&[ret, promise], false, e.span))
    }

    /// Common type of two branches (coercing one to the other, or both to `exp`), else their
    /// union, as in TypeScript (`qty ? qty : "none"` is a `number | string`).
    pub(crate) fn unify_branches(
        &mut self,
        t: hir::Expr,
        f: hir::Expr,
        exp: Option<TyId>,
    ) -> (hir::Expr, hir::Expr, TyId) {
        let (never, error) = (self.cx.ty.never, self.cx.ty.error);
        if t.ty == f.ty {
            let ty = t.ty;
            return (t, f, ty);
        }
        if t.ty == never {
            let ty = f.ty;
            return (t, f, ty);
        }
        if f.ty == never {
            let ty = t.ty;
            return (t, f, ty);
        }
        if t.ty == error || f.ty == error {
            return (t, f, error);
        }
        let (t, f, joined) = self.any_join(t, f, exp);
        if let Some(ty) = joined {
            return (t, f, ty);
        }
        let (t, f) = self.iterator_join(t, f);
        if let Some(ty) = self.promise_join(t.ty, f.ty) {
            let (t, f) = (self.coerce(t, ty), self.coerce(f, ty));
            return (t, f, ty);
        }
        // A failed conversion may give back a changed branch (a literal no longer written as
        // one), so each is tried on a copy: the branch as checked still converts to `exp` (#3370).
        let tt = t.ty;
        let f = match self.try_coerce(f.clone(), tt) {
            Ok(f) => return (t, f, tt),
            Err(_) => f,
        };
        let ft = f.ty;
        let t = match self.try_coerce(t.clone(), ft) {
            Ok(t) => return (t, f, ft),
            Err(_) => t,
        };
        // `c ? { a: x } : { a: n }` with an `f32` `x` and a number `n` (`number_reads`).
        self.join_as_number(&t, ft);
        self.join_as_number(&f, tt);
        // Containers of promises join before a context type still being inferred is met (`c ?
        // [Promise.reject(e)] : [p]` passed for a `Promise<T>[]`), as array elements do.
        let inferring = exp.is_none_or(|e| self.cx.ty.has_error(e));
        if inferring && (self.promise_container(tt) || self.promise_container(ft)) {
            if let Some(j) = self.join_promises(tt, ft) {
                let t = self.coerce(t, j);
                let f = self.coerce(f, j);
                return (t, f, j);
            }
        }
        // `c ? r[k] : null`: the caller converts it to the expected type (`lazy_value_as`).
        if let Some(both) = self.lazy_or_null(&t, &f) {
            let (t, f) = (self.coerce(t, both), self.coerce(f, both));
            return (t, f, both);
        }
        if let Some(e) = exp.filter(|e| *e != error) {
            let t = self.coerce(t, e);
            let f = self.coerce(f, e);
            return (t, f, e);
        }
        // Promises join (`c ? Promise.reject(e) : Promise.resolve(1)`, `promise_array`).
        if let Some(j) = self.join_promises(tt, ft) {
            let t = self.coerce(t, j);
            let f = self.coerce(f, j);
            return (t, f, j);
        }
        let unit = self.cx.ty.unit;
        if tt == unit || ft == unit {
            self.report_mismatch(tt, &f);
            return (t, f, tt);
        }
        let span = t.span.to(f.span);
        self.union_join(t, f, span)
    }
}

/// Is `e` the literal `[]`, an array literal of such ones (`[[], []]`), or a conditional of such
/// arms (`c ? [] : []`)?
fn only_empty_arrays(e: &ast::Expr) -> bool {
    match &super::object_builtins::strip_parens(e).kind {
        ast::ExprKind::Cond { then, els, .. } => only_empty_arrays(then) && only_empty_arrays(els),
        ast::ExprKind::Array(xs) => xs.iter().all(only_empty_arrays),
        _ => false,
    }
}

/// The `null` / `undefined` literals `e` may give: itself, or the arms of a conditional
/// (`c ? null : undefined`), so the branch is checked against a type holding them.
fn written_nothings(e: &ast::Expr) -> Option<Nothing> {
    match &e.kind {
        ast::ExprKind::Paren(inner) => written_nothings(inner),
        ast::ExprKind::Cond { then, els, .. } => {
            match (written_nothings(then), written_nothings(els)) {
                (Some(a), Some(b)) => Some(a.join(b)),
                (a, b) => a.or(b),
            }
        }
        _ => nothing_word(e).map(|w| match w {
            "null" => Nothing::Null,
            _ => Nothing::Undefined,
        }),
    }
}

/// An arm that keeps its literal: `"a" as const`, or with `plain` (a `const`'s conditional) a
/// string literal `"a"` or `` `a` `` (`plain_str`); a nested conditional of such arms.
pub(super) fn kept_arm(e: &ast::Expr, plain: bool) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => kept_arm(inner, plain),
        ast::ExprKind::Cast { ty, .. } => super::member::is_as_const(ty),
        _ if plain_str(e).is_some() => plain,
        ast::ExprKind::Cond { then, els, .. } => kept_arm(then, plain) && kept_arm(els, plain),
        _ => false,
    }
}

/// May the branch `e` of a conditional be a promise: is it no literal, operation or `await`?
fn may_be_promise(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &super::object_builtins::strip_parens(e).kind {
        E::Cond { then, els, .. } => may_be_promise(then) || may_be_promise(els),
        E::Call { .. } | E::New { .. } | E::Ident(_) | E::Member { .. } | E::Index { .. } => true,
        _ => false,
    }
}

/// The returned `e` with `null` for each `new Promise(…)` it may give, whose places go to `sites`.
fn without_new(e: &ast::Expr, sites: &mut Vec<Span>) -> ast::Expr {
    use ast::ExprKind as E;
    let inner = super::object_builtins::strip_parens(e);
    let kind = match &inner.kind {
        E::New { .. } if makes_promise(inner) => {
            sites.push(inner.span);
            E::Lit(ast::Lit::Null)
        }
        E::Cond { cond, then, els } => E::Cond {
            cond: cond.clone(),
            then: Box::new(without_new(then, sites)),
            els: Box::new(without_new(els, sites)),
        },
        _ => return e.clone(),
    };
    ast::Expr {
        kind,
        ..inner.clone()
    }
}
