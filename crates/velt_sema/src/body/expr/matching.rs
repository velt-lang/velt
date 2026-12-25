//! The null-handling operators, desugared into matches on `T | null`: `x == null` /
//! `x != null` (as values), `a ?? b`, and optional chaining `a?.b`, `a?.m()`, `a?.[i]`, `f?.()`.
//!
//! `a ?? b` yields an owned value: when `a` is a place with a non-Copy payload, the payload is
//! moved out of it (the place is consumed).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::places::{is_place, seen_place};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, Nothing, PatKind as P, TyId, UseMode};

impl FnCx<'_, '_> {
    /// A synthesized binding for a desugared match on `T | null`.
    pub(crate) fn option_binding(
        &mut self,
        s: &hir::Expr,
        payload: TyId,
        name: &str,
        consume: bool,
    ) -> (hir::LocalId, UseMode) {
        let copy = self.cx.is_copy(payload);
        let mode = if copy {
            UseMode::Copy
        } else if seen_place(s) && !consume {
            UseMode::Borrow
        } else {
            UseMode::Move
        };
        let l = self.new_local(name, payload, false, s.span, LocalKind::Bind);
        (l, mode)
    }

    pub(super) fn bool_lit(&self, b: bool, span: Span) -> hir::Expr {
        self.mk(H::Lit(hir::Lit::Bool(b)), self.cx.ty.bool_, span)
    }

    /// `x == null` / `x != null` as a value.
    /// `other == null` / `other == undefined` (`word`), `==` or `===` (`strict`). `==` tests
    /// for either nothing; `===` with the nothing the type lacks (`x === null` on a
    /// `T | undefined`) is constant (`false`, `!==` `true`), as in JavaScript.
    pub(crate) fn null_compare(
        &mut self,
        other: &ast::Expr,
        word: &str,
        strict: bool,
        is_eq: bool,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.cast_null_compare(other, word, strict, is_eq, span) {
            return h;
        }
        let mut s = self.only_tested(other, |s| {
            s.chain_operand(other, |s| s.test_operand(other, None, Want::Borrow))
        });
        // A narrowed value may be tested again (TS allows it): compare the value itself.
        while let H::UnwrapSome(base, _) = s.kind {
            s = *base;
        }
        self.array_used_in_place(&s);
        let s = match self.json_null_compare(s, word, strict, is_eq, span) {
            Ok(h) => return h,
            Err(s) => *s,
        };
        if self.cx.dynamic(s.ty).is_some() {
            return self.dynamic_null_compare(s, word, strict, is_eq, span);
        }
        // A type parameter (or a union with one, `T | string`): which nothings the value holds
        // depends on the instantiation (`T = number | null`), so the test is made there.
        if self.param_shaped(s.ty) {
            return self.null_compare_test(s, word, strict, is_eq, span);
        }
        // A `void` result (a field `{ k: log() }.k`, an element `[log()][0]`) is `undefined`
        // at run time, as in JavaScript: `=== undefined` and `== null` hold, `=== null` doesn't.
        if s.ty == self.cx.ty.unit {
            let holds = !(strict && word == "null");
            // So is an element past the end (`xs[5]`): the array and the index are evaluated,
            // the element isn't read.
            if let Some((stmts, cond, _)) = self.element_test(other) {
                let c = self.expr(&cond, Some(self.cx.ty.bool_), Want::Move);
                let e = self.constant_test(c, holds == is_eq, span);
                return self.with_temps_value(stmts, e);
            }
            return self.constant_test(s, holds == is_eq, span);
        }
        if self.never_nullish(s.ty) {
            let s = match strict && word == "null" || self.uses_proxy() {
                true => s,
                // The `undefined` of an unset union field (maybe_undefined.rs).
                false => match self.undefined_union_test(s, is_eq, span) {
                    Ok(test) => return test,
                    Err(s) => s,
                },
            };
            if self.parts_may_hold_nothing(s.ty) {
                let held = s.clone();
                let test = self.nothing_compare(other, s, (word, strict, is_eq), span);
                return match strict && word == "null" {
                    true => test,
                    false => self.bool_if_undefined(&held, is_eq, test),
                };
            }
            // TS accepts a test of a value that is never nullish (a defensive check). An array
            // may be the `undefined` box of an unset field (maybe_undefined.rs).
            let holds = !(strict && word == "null");
            if holds && self.missing_untested(&s, other) {
                return self.missing_compare(s, is_eq, span);
            }
            let held = s.clone();
            let fold = self.never_null_compare(other, s, (holds, is_eq), span);
            return self.bool_if_undefined(&held, holds == is_eq, fold);
        }
        // An option of a type parameter that allows `undefined` (`x?: T`): which nothings the
        // value can hold depends on the instantiation (`T = string | null` holds `null` too), so
        // the test is made there. (A `T | null` keeps its one test: its `null` is `T`'s too.)
        // So is a union with a type parameter among its members (`T | string | undefined` at
        // `T = number | null` holds `null` as its `T` member, #1268).
        if self.param_payload(s.ty) {
            let union = self.param_union(s.ty);
            match (strict, word, self.cx.ty.nothing_of(s.ty)) {
                (true, "null", Some(Nothing::Undefined)) => {
                    let b = self.cx.ty.bool_;
                    let e = self.intrinsic(hir::Intrinsic::IsNull, vec![s], b, span);
                    return self.negated(e, !is_eq, span);
                }
                (true, "null", Some(_)) if union => {
                    let b = self.cx.ty.bool_;
                    let e = self.intrinsic(hir::Intrinsic::IsNull, vec![s], b, span);
                    return self.negated(e, !is_eq, span);
                }
                (true, "undefined", Some(Nothing::Undefined)) if union => {
                    let e = self.undefined_test(s, span);
                    return self.negated(e, !is_eq, span);
                }
                (false, _, Some(n)) if n.has_undefined() || union || self.void_is_nothing() => {
                    let b = self.cx.ty.bool_;
                    let e = self.intrinsic(hir::Intrinsic::IsNullish, vec![s], b, span);
                    return self.negated(e, !is_eq, span);
                }
                _ => {}
            }
        }
        match (strict, word, self.cx.ty.nothing_of(s.ty)) {
            // A `T | undefined` is never `null`: still evaluated, then constant. TypeScript
            // accepts it; a warning says so, since an optional parameter or field left out is
            // `undefined`, not `null` (code written when it was `null` tests the wrong one).
            (true, "null", Some(Nothing::Undefined)) => {
                if !self.cx.scopes[self.module].is_std && !self.null_flag_read {
                    let tn = self.cx.display(s.ty);
                    let (op, value, loose) = match is_eq {
                        true => ("===", "false", "=="),
                        false => ("!==", "true", "!="),
                    };
                    let mut d = Diagnostic::error(
                        format!("this `{op} null` is always {value}: `{tn}` is never `null`"),
                        span,
                    )
                    .with_note("an optional parameter or field left out is `undefined`, not `null`")
                    .with_note(format!(
                        "write `{loose} null` to test for either, or `{op} undefined`"
                    ));
                    d.severity = velt_common::Severity::Warning;
                    self.cx.error(d);
                }
                self.constant_test(s, !is_eq, span)
            }
            // The `null` of a `T | null` may stand for JavaScript's `undefined` in this phase
            // (an absent optional field, `Map.get`, `find`): which one is not known.
            (true, "undefined", Some(Nothing::Null)) => {
                let tn = self.cx.display(s.ty);
                let op = if is_eq { "===" } else { "!==" };
                let loose = if is_eq { "==" } else { "!=" };
                self.cx.error(
                    Diagnostic::error(
                        format!("`{op} undefined` on a `{tn}` is not supported yet (#930)"),
                        span,
                    )
                    .with_note("its `null` may be JavaScript's `undefined` (an absent optional field, `Map.get`, `find`), which later phases of #930 give their own value")
                    .with_note(format!("to test for either, write `{loose} null`")),
                );
                self.error_expr(span)
            }
            // One nothing of a `T | null | undefined`.
            (true, _, Some(Nothing::Both)) => {
                let which = if word == "null" {
                    Nothing::Null
                } else {
                    Nothing::Undefined
                };
                let sty = s.ty;
                let arms = vec![
                    hir::Arm {
                        pat: self.one_nothing_pat(which, sty, span),
                        guard: None,
                        body: self.bool_lit(is_eq, span),
                    },
                    hir::Arm {
                        pat: self.pat(P::Wildcard, sty, span),
                        guard: None,
                        body: self.bool_lit(!is_eq, span),
                    },
                ];
                let kind = H::Match {
                    scrutinee: Box::new(s),
                    arms,
                };
                self.mk(kind, self.cx.ty.bool_, span)
            }
            _ => self.null_test(s, is_eq, span),
        }
    }

    /// Is `t` an option whose value type is a type parameter, or a union with one among its
    /// members (`T | undefined`, `T | string | undefined`)?
    pub(super) fn param_payload(&self, t: TyId) -> bool {
        let Some(core) = self.cx.ty.core(t) else {
            return false;
        };
        let members = match self.cx.union_def(core) {
            Some((_, members)) => members,
            None => vec![core],
        };
        // (A `void | null` holds its `undefined` as a `T | null` at `T = void` does.)
        core == self.cx.ty.unit || members.iter().any(|m| self.instance_valued(*m))
    }

    /// Is `t` a type parameter, or a deferred type standing for one instantiation's value type
    /// (`T[K]`, a generic alias's body): its nothings and `typeof` tag are known only there.
    pub(super) fn instance_valued(&self, t: TyId) -> bool {
        use hir::{TyKind, TyOp};
        matches!(
            self.cx.ty.kind(t),
            TyKind::Param(_) | TyKind::Op(TyOp::Inline(_) | TyOp::Alias(_), _)
        )
    }

    /// A value whose type is a type parameter (or a deferred `T[K]` or `T & {…}`) as an `any`
    /// (a share of a variable), so `typeof` tells the instantiation's value at run time (#1036);
    /// also a `T | undefined`, `T | null` or `T | null | undefined` (its nothing, or the payload's
    /// tag); other values as they are.
    pub(crate) fn param_as_any(&mut self, s: hir::Expr) -> hir::Expr {
        let core = self.cx.ty.core(s.ty).unwrap_or(s.ty);
        // `T & { n?: number }` too: a branded primitive at `T = number` (#1313).
        let intersect = matches!(
            self.cx.ty.kind(core),
            hir::TyKind::Op(hir::TyOp::Intersect, _)
        );
        let Some(any) = self
            .any_ty()
            .filter(|_| intersect || self.instance_valued(core) || self.json_valued(core))
        else {
            return s;
        };
        let s = self.share_if_place(s);
        self.coerce(s, any)
    }

    /// Is `t` a union (or an option of one) with a type parameter among its members?
    pub(super) fn param_union(&mut self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        let members = self.cx.union_members(core).unwrap_or_default();
        members.iter().any(|m| self.instance_valued(*m))
    }

    /// Is `t` a type parameter, or a union (not an option) with one among its members?
    pub(super) fn param_shaped(&mut self, t: TyId) -> bool {
        if self.cx.ty.opt_payload(t).is_some() {
            return false;
        }
        self.instance_valued(t) || self.param_union(t)
    }

    /// `s === undefined` of a `T | string | undefined` (`param_union`), tested for the
    /// instantiated type: nullish and not `null`.
    pub(super) fn undefined_test(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let (sty, b) = (s.ty, self.cx.ty.bool_);
        let (l, mode) = self.option_binding(&s, sty, "<tested>", false);
        let mut s = s;
        if mode == UseMode::Move {
            self.force_move(&mut s);
        }
        let v = |this: &Self| this.mk(H::Local(l, UseMode::Borrow), sty, span);
        let nullish = self.intrinsic(hir::Intrinsic::IsNullish, vec![v(self)], b, span);
        let null = self.intrinsic(hir::Intrinsic::IsNull, vec![v(self)], b, span);
        let not_null = self.negated(null, true, span);
        let test = H::Logical {
            op: hir::LogicOp::And,
            lhs: Box::new(nullish),
            rhs: Box::new(not_null),
        };
        let arms = vec![hir::Arm {
            pat: self.pat(P::Binding(l, mode), sty, span),
            guard: None,
            body: self.mk(test, b, span),
        }];
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, b, span)
    }

    /// `s`, evaluated, then `value`.
    pub(super) fn constant_test(&mut self, s: hir::Expr, value: bool, span: Span) -> hir::Expr {
        let sty = s.ty;
        let arms = vec![hir::Arm {
            pat: self.pat(P::Wildcard, sty, span),
            guard: None,
            body: self.bool_lit(value, span),
        }];
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, self.cx.ty.bool_, span)
    }

    /// `s == null` / `s != null` of a checked `T | null` value.
    pub(crate) fn null_test(&mut self, s: hir::Expr, is_eq: bool, span: Span) -> hir::Expr {
        let sty = s.ty;
        let arms = if self.is_three_state(sty) {
            let any = self.pat(P::Wildcard, self.present_payload(sty).unwrap_or(sty), span);
            vec![
                hir::Arm {
                    pat: self.present_pat(any, sty, span),
                    guard: None,
                    body: self.bool_lit(!is_eq, span),
                },
                hir::Arm {
                    pat: self.pat(P::Wildcard, sty, span),
                    guard: None,
                    body: self.bool_lit(is_eq, span),
                },
            ]
        } else {
            vec![
                hir::Arm {
                    pat: self.pat(P::None, sty, span),
                    guard: None,
                    body: self.bool_lit(is_eq, span),
                },
                hir::Arm {
                    pat: self.pat(P::Wildcard, sty, span),
                    guard: None,
                    body: self.bool_lit(!is_eq, span),
                },
            ]
        };
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, self.cx.ty.bool_, span)
    }

    /// `a ?? b` → `match (a) { Some(v) => v, null => b }`.
    /// `x!` is `x ?? panic(…)`: TS trusts the assertion, Velt checks it. On a value that is never
    /// `null` it is the value itself, as in TS.
    pub(crate) fn non_null(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        self.non_null_of(inner, exp, want, false, span)
    }

    /// `x!` passed for a borrowed parameter: a variable (or a path of fields) stays where it
    /// is and the callee gets another reference to its value, as it gets the variable itself
    /// for `x` (#1196: `new WeakRef(k!)` keeps its target while `k` lives, as in JS, where the
    /// moved value would be dropped after the call).
    pub(crate) fn non_null_arg(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        self.non_null_of(inner, exp, Want::Borrow, true, span)
    }

    /// `inner!`; with `keep`, a place is not consumed (`non_null_arg`).
    fn non_null_of(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        if nothing_lit(inner).is_some() {
            return self.asserted_nothing(inner, exp, span);
        }
        let mut h = self.asserted_read(inner, exp, want, span);
        let payload = self.cx.ty.opt_payload(h.ty);
        if let (Want::Move, H::Global(d)) = (want, &h.kind) {
            // `const v = K!` takes over what `K` names, as `const v = K` does (a table is
            // reported by `force_move`).
            if !crate::body::pure_init::is_table(self.cx, *d) {
                let name = self.cx.global(*d).map(|g| g.name.clone());
                self.moved_out_of_const(*d, payload.unwrap_or(h.ty), span, name);
            }
        }
        if payload.is_none() {
            // `const v = q!` (a `q` known to be present) takes over what `q` names, as
            // `const v = q` does: a place used by value is moved (or shared, when used
            // again), not copied.
            if want == Want::Move && is_place(&h) {
                self.force_move(&mut h);
            }
            return h;
        }
        let msg = "non-null assertion failed: the value is null";
        let read = h.span;
        let h = self.non_null_present(h, msg, exp, keep, span);
        self.same_array_read(h.span, read);
        h
    }

    /// The payload of the nullable value `h`, or a panic with `msg` when it is nullish; with
    /// `keep`, a place is borrowed, not consumed.
    pub(crate) fn checked_present(
        &mut self,
        h: hir::Expr,
        msg: &str,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let msg = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Lit(ast::Lit::Str(msg.into())),
            span,
        };
        self.checked_present_with(h, msg, exp, keep, span)
    }

    /// [`checked_present`](Self::checked_present) with the message computed by `msg` (a string
    /// expression, evaluated only when `h` is nullish).
    pub(crate) fn checked_present_with(
        &mut self,
        h: hir::Expr,
        msg: ast::Expr,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let mk = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span,
        };
        let panic = mk(ast::ExprKind::Call {
            callee: Box::new(mk(ast::ExprKind::Ident(ast::Ident {
                name: "panic".into(),
                span,
            }))),
            type_args: vec![],
            args: vec![msg],
            optional: false,
        });
        let keep = keep && is_place(&h) && self.cx.dynamic(h.ty).is_none();
        self.nullish_checked_keeping(h, &panic, exp, keep, span)
    }

    /// `h ?? rhs` for an `rhs` written as an expression; with `keep`, a place is borrowed.
    pub(crate) fn present_or_expr(
        &mut self,
        h: hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let keep = keep && is_place(&h) && self.cx.dynamic(h.ty).is_none();
        self.nullish_checked_keeping(h, rhs, exp, keep, span)
    }

    /// `match s { present v => f(v), nothing => none }` for an option `s`, borrowing a place.
    pub(crate) fn present_match(
        &mut self,
        mut s: hir::Expr,
        f: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
        none: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let payload = self
            .present_payload(s.ty)
            .expect("ICE: present_match of a value that is never nothing");
        let (l, mode) = self.option_binding(&s, payload, "<present>", false);
        if mode == UseMode::Move {
            self.force_move(&mut s);
        }
        let v = self.mk(H::Local(l, mode), payload, span);
        let body = f(self, v);
        let (ty, sty) = (body.ty, s.ty);
        let some = self.pat(P::Binding(l, mode), payload, span);
        let (guard, rest) = self.present_guard(sty, l, payload, span);
        let arms = vec![
            hir::Arm {
                pat: self.present_pat(some, sty, span),
                guard,
                body,
            },
            hir::Arm {
                pat: rest,
                guard: None,
                body: none,
            },
        ];
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, ty, span)
    }

    pub(crate) fn nullish(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.asserted_dynamic_nullish(lhs, rhs, exp, span) {
            return h;
        }
        if let Some((a, right)) = self.regrouped(lhs, rhs) {
            return self.nullish(a, &right, exp, want, span);
        }
        // `(a && xs[i]) ?? d`; `xs[i] ?? d` itself is `never_null_nullish`'s.
        if matches!(
            super::object_builtins::strip_parens(lhs).kind,
            ast::ExprKind::Binary { .. } | ast::ExprKind::Cond { .. }
        ) {
            self.asks_for_element(lhs);
        }
        let s = self.only_tested(lhs, |s| {
            s.chain_operand(lhs, |s| s.test_operand(lhs, None, Want::Borrow))
        });
        if let Some(h) = self.empty_element_nullish(lhs, &s, rhs, exp, span) {
            return h;
        }
        // A read narrowed to no member stops before the right side.
        if s.ty == self.cx.ty.never {
            self.expr(rhs, exp, Want::Move);
            return s;
        }
        let s = self.json_value_or_null(s);
        // A `void` result is `undefined`: the left side runs, the value is the right side's. A
        // `push` that gives nothing here (`push_rule.rs`) is a number in TypeScript: the left.
        if s.ty == self.cx.ty.unit && !self.array_push(lhs) {
            return self.always_nullish(s, rhs, exp, span);
        }
        // `x ?? r.k` with an `any` default is `any`, as in TypeScript (#2065).
        if let Some(t) = self.any_default(s.ty, rhs, exp) {
            let s = self.coerce(s, t);
            return self.dynamic_nullish(s, rhs, span);
        }
        if self.param_shaped(s.ty) {
            return self.param_nullish(s, rhs, span);
        }
        if self.never_nullish(s.ty) {
            if self.parts_may_hold_nothing(s.ty) {
                return self.nothing_nullish(lhs, s, rhs, (exp, want), span);
            }
            // A variable holding `s[i]` (str_index.rs); `s[i]` itself is tested by its index.
            if self.missing_untested(&s, lhs) {
                let s = match self.group_or(s, rhs, span) {
                    Ok(either) => return either,
                    Err(s) => self.missing_option(s),
                };
                return self.nullish_checked(s, rhs, exp, span);
            }
            // TS accepts `??` on a value that is never nullish: the value itself.
            return self.keeping_defaults(|c| c.never_null_nullish(lhs, s, rhs, (exp, want), span));
        }
        self.nullish_checked(s, rhs, exp, span)
    }

    /// `s ?? rhs` of a checked left side (also `s || rhs` on a nullable object).
    pub(crate) fn nullish_checked(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        self.nullish_checked_keeping(s, rhs, exp, false, span)
    }

    /// `s ?? rhs`; with `keep`, a place `s` is borrowed, not consumed (its payload, used as a
    /// value, is another reference to it).
    fn nullish_checked_keeping(
        &mut self,
        mut s: hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let lhs_span = s.span;
        if self.cx.dynamic(s.ty).is_some() {
            return self.dynamic_nullish(s, rhs, span);
        }
        s = self.flatten_chain(s);
        let Some(payload) = self.present_payload(s.ty) else {
            if !self.cx.ty.is_bottom(s.ty) {
                let tn = self.cx.display(s.ty);
                self.cx.error(
                    Diagnostic::error(
                        format!("`??` needs a `T | null` value on the left, found `{tn}`"),
                        lhs_span,
                    )
                    .with_note("the left side is never null"),
                );
            }
            self.expr(rhs, exp, Want::Move);
            return self.error_expr(span);
        };
        if payload == self.cx.ty.never {
            return self.always_nullish(s, rhs, exp, span);
        }
        let (l, mode) = self.option_binding(&s, payload, "<nullish>", !keep);
        self.note_std_ints(l, &s);
        if mode == UseMode::Move {
            self.force_move(&mut s);
        }
        // An untyped default (`n ?? 0`) takes the payload's type; `x ?? null` and
        // `x ?? undefined` give the payload's option with that nothing (`string | undefined`
        // `?? null` is a `string | null`, as in TypeScript, and so is a `string | null |
        // undefined` `?? null`).
        let hint = match (nothing_lit(rhs), exp) {
            (Some(n), _) => self.cx.ty.option_of(payload, n),
            // An expected `P | undefined` of the payload `P` itself (`n.f = o.f ?? (c ? a : b)`
            // on an optional field): a default that is never nothing gives a `P`, as in
            // TypeScript, where the expected option would make it a `P | undefined`.
            (_, Some(e))
                if !super::ops::untyped(rhs)
                    && e != payload
                    && self.cx.ty.core(e) == Some(payload)
                    && self.never_nothing_with(rhs, payload) =>
            {
                payload
            }
            (_, Some(e)) if !super::ops::untyped(rhs) => e,
            // `(a ?? xs[i]) || b`: `undefined` past the end (`past_end`).
            _ if self.value_asked(rhs) => self.cx.ty.option_of(payload, Nothing::Undefined),
            // `x ?? (c ? y : null)`: a default that may be nothing makes the result an option
            // too, as in TypeScript.
            _ => match nothing_branch(rhs) {
                Some(n) => self.cx.ty.option_of(payload, n),
                None => payload,
            },
        };
        // `known ?? { a: 2, ...n }`: a default with fields of its own (`spread_lost.rs`).
        let open = exp.is_none_or(|e| e == self.cx.ty.error);
        let apart = open && self.spread_apart(rhs, payload, rhs.span);
        let d = self.expr(rhs, (!apart).then_some(hint), Want::Move);
        let d = self.any_right(payload, d, rhs);
        self.nullish_match(s, (l, mode), payload, (d, apart), exp, span)
    }

    /// `s ?? d` for checked HIR operands (an optional field over an earlier one in an object
    /// spread, `spread.rs`).
    pub(crate) fn nullish_exprs(
        &mut self,
        mut s: hir::Expr,
        d: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let payload = self
            .present_payload(s.ty)
            .expect("ICE: `??` of a non-option");
        let (l, mode) = self.option_binding(&s, payload, "<spread>", true);
        if mode == UseMode::Move {
            self.force_move(&mut s);
        }
        self.nullish_match(s, (l, mode), payload, (d, false), None, span)
    }

    /// The match `s ?? d` lowers to, with `l` bound to the payload. `apart`: `d` has a type of its
    /// own, which doesn't convert to the payload's without losing fields.
    fn nullish_match(
        &mut self,
        s: hir::Expr,
        (l, mode): (hir::LocalId, UseMode),
        payload: TyId,
        (d, apart): (hir::Expr, bool),
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let opt = self.cx.ty.option(payload);
        let mut v = self.mk(H::Local(l, mode), payload, span);
        let two_state = |cx: &crate::ctx::Ctx, t: TyId| {
            cx.ty.core(t) == Some(payload) && cx.ty.nothing_of(t) != Some(Nothing::Both)
        };
        let (ty, d) = if d.ty == opt || two_state(self.cx, d.ty) {
            let dty = d.ty;
            v = self.mk(H::WrapSome(Box::new(v)), dty, span);
            (dty, d)
        } else {
            let (value, d, ty) = match apart {
                true => self.join_apart(v, d, span),
                false => self.nullish_join(v, d, payload, exp),
            };
            v = value;
            (ty, d)
        };
        let sty = s.ty;
        let some = self.pat(P::Binding(l, mode), payload, span);
        let (guard, rest) = self.present_guard(sty, l, payload, span);
        let arms = vec![
            hir::Arm {
                pat: self.present_pat(some, sty, span),
                guard,
                body: v,
            },
            hir::Arm {
                pat: rest,
                guard: None,
                body: d,
            },
        ];
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, ty, span)
    }

    /// The type of `s ?? d` with `v` the non-null payload of `s`: an `any` when either is one
    /// and an `any` is expected (`any_join`), else the payload's type when `d` converts to it, else `d`'s when the payload
    /// converts to that, else their union, as in TypeScript (`n ?? "none"` with
    /// `n: number | null` is a `number | string`).
    pub(crate) fn nullish_join(
        &mut self,
        v: hir::Expr,
        d: hir::Expr,
        payload: TyId,
        exp: Option<TyId>,
    ) -> (hir::Expr, hir::Expr, TyId) {
        let (v, d, joined) = match self.any_default_join(v, d) {
            (v, d, None) => self.any_join(v, d, exp),
            joined => joined,
        };
        if let Some(ty) = joined {
            return (v, d, ty);
        }
        let iterator = self.is_iterator_value(v.ty);
        let (v, d) = self.iterator_join(v, d);
        let payload = match iterator && v.ty != payload {
            true => v.ty,
            false => payload,
        };
        // Each conversion is tried on a copy: a failed one may give back a changed value (a
        // literal no longer written as one), which then no longer converts to `exp` (#3370).
        let d = match self.try_coerce(d.clone(), payload) {
            Ok(d) => return (v, d, payload),
            Err(_) => d,
        };
        let dty = d.ty;
        let v = match self.try_coerce(v.clone(), dty) {
            Ok(v) => return (v, d, dty),
            Err(_) => v,
        };
        // Both as the expected type (`d ?? "none"` against `Named | "none"`).
        if let Some(e) = exp.filter(|e| *e != self.cx.ty.error) {
            if let (Ok(cv), Ok(cd)) = (self.try_coerce(v.clone(), e), self.try_coerce(d.clone(), e))
            {
                return (cv, cd, e);
            }
        }
        let span = d.span;
        let union = self.cx.union_of(&[payload, dty], false, span);
        if union == self.cx.ty.error {
            return (v, d, union);
        }
        let v = self.coerce(v, union);
        let d = self.coerce(d, union);
        (v, d, union)
    }
}

/// The nothing a branch of `e` is: `null` or `undefined` itself, or in an arm of `c ? a : b`.
fn nothing_branch(e: &ast::Expr) -> Option<Nothing> {
    match &e.kind {
        ast::ExprKind::Cond { then, els, .. } => {
            nothing_branch(then).or_else(|| nothing_branch(els))
        }
        ast::ExprKind::Paren(inner) => nothing_branch(inner),
        _ => nothing_lit(e),
    }
}

/// The nothing `e` is written as (`null`, `undefined`), if it is one of those literals.
pub(super) fn nothing_lit(e: &ast::Expr) -> Option<Nothing> {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Null) => Some(Nothing::Null),
        ast::ExprKind::Lit(ast::Lit::Undefined) => Some(Nothing::Undefined),
        ast::ExprKind::Paren(inner) => nothing_lit(inner),
        _ => None,
    }
}
