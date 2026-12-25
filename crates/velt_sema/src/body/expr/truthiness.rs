//! Truthiness, as in JavaScript: conditions (`if`, loops, `?:`) and the operands of `!`, `&&`
//! and `||` test a value of any type. `false`, `null`, `0` (of every number type, also `-0`),
//! `NaN` and `""` are falsy; every other value is truthy, objects, arrays and functions always.
//! A nullable is truthy when it is not `null` and its payload is truthy; `if (!user) return;`
//! narrows like `if (user === null) return;`. Each test is one compare: `x != 0` on an integer,
//! `x != 0 && x == x` on a float (one ordered compare once optimized), `s.length != 0` on a
//! string. A value of a type parameter `T` is tested by `Intrinsic::Truthy`, which lowering
//! turns into the test of each instantiation's type. `void` values are not conditions.
//!
//! `&&` / `||` are logical (a `bool`) when a `bool` is expected or both sides are `bool`s.
//! Otherwise they return an operand like JS: `a || b` is `a` when `a` is truthy, else `b`; `a &&
//! b` is `b` when `a` is truthy, else `a`. The type is TypeScript's: the left side's (without
//! `null` for `||`) joined with the right side's, a union when they differ. On a nullable object
//! `a || b` is `a ?? b`, and `a && b` is `b` when `a` is there, else `a`.

use velt_common::Span;
use velt_syntax::ast;

use super::never_null::is_nullish;
use crate::body::narrow::{nothing_word, Fact};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{
    self, BinOp, DefId, ExprKind as H, Intrinsic, LitValue, LogicOp, PatKind as P, TyId, TyKind,
    UseMode,
};

/// How a value of some type is tested.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Test {
    /// `bool`, a union of `bool` literals (or `never` / an error, which already reported).
    Bool,
    /// Any integer width: falsy when `0`.
    Int,
    /// `f64` / `f32`: falsy when `0`, `-0` or `NaN`.
    Float,
    /// Falsy when `""`.
    Str,
    /// `T | null` with payload `T`.
    Option(TyId),
    /// A union type: each member is tested.
    Union,
    /// An enum without payloads: falsy for a member whose value is `0` or `""`.
    Enum(DefId),
    /// A literal type: its one value is truthy or not.
    Const(bool),
    /// Objects, arrays, functions, ...: always truthy.
    Object,
    /// A type parameter: the test of the type it is instantiated with (`Intrinsic::Truthy`).
    Generic,
    /// `any` / `unknown`: the test of the type the value holds (`Intrinsic::AnyTruthy`).
    Dynamic,
    /// `void`, an enum with payloads: not a condition.
    Rejected,
}

impl FnCx<'_, '_> {
    /// Check `e` as a condition, as a `bool`.
    pub(crate) fn cond(&mut self, e: &ast::Expr) -> hir::Expr {
        self.note_key_use(e, super::KeyUse::Tested);
        // `if (r.issues)` that only the member decides: a test of the member's tag.
        if let Some(h) = self.presence_cond(e) {
            return h;
        }
        let b = self.cx.ty.bool_;
        let h = self.only_tested(e, |s| s.test_operand(e, Some(b), Want::Borrow));
        self.array_used_in_place(&h);
        self.truthy(h)
    }

    /// `h` tested for truthiness, as a `bool` (an error if its type cannot be tested).
    pub(crate) fn truthy(&mut self, h: hir::Expr) -> hir::Expr {
        let (b, span) = (self.cx.ty.bool_, h.span);
        match self.test_of(h.ty) {
            Test::Bool => self.coerce(h, b),
            Test::Int => {
                let h = self.unbrand(h);
                let zero = self.mk(H::Lit(hir::Lit::Int(0)), h.ty, span);
                self.compare(BinOp::NotEq, h, zero)
            }
            // An `f16`/`bf16` tests the `f32` it widens to (#2049).
            Test::Float => {
                let h = self.storage_widened(h);
                self.float_truthy(h)
            }
            Test::Str => {
                let h = self.unbrand(h);
                let usize_ = self.cx.ty.usize;
                let len = self.intrinsic(Intrinsic::StrLen, vec![h], usize_, span);
                let zero = self.mk(H::Lit(hir::Lit::Int(0)), usize_, span);
                self.compare(BinOp::NotEq, len, zero)
            }
            Test::Option(p) => self.option_truthy(h, p),
            Test::Union => self
                .map_members(h, b, &mut |s, v| Some(s.truthy(v)))
                .expect("ICE: truthiness of a union value"),
            Test::Enum(d) => self.enum_truthy(h, d),
            Test::Const(c) => self.then_const(h, c),
            Test::Object if self.may_hold_nothing(h.ty) => {
                let (held, test) = (h.clone(), self.generic_truthy(h));
                self.bool_if_undefined(&held, false, test)
            }
            Test::Object => self.object_truthy(h),
            Test::Generic => self.generic_truthy(h),
            Test::Dynamic => self.intrinsic(Intrinsic::AnyTruthy, vec![h], b, span),
            Test::Rejected => {
                self.report_condition(&h);
                self.error_expr(span)
            }
        }
    }

    pub(super) fn test_of(&mut self, t: TyId) -> Test {
        if self.cx.dynamic(t).is_some() {
            return Test::Dynamic;
        }
        if t == self.cx.ty.bool_ || self.cx.ty.is_bottom(t) {
            return Test::Bool;
        }
        // `true`, or a union of `bool` literals (`r.done` of `{ done: false; .. } | { done: true }`).
        if self.cx.has_literal_member(t) && self.cx.widened(t) == self.cx.ty.bool_ {
            return Test::Bool;
        }
        if let Some(v) = self.cx.lit_value(t) {
            return Test::Const(lit_truthy(&v));
        }
        let t = self.cx.brand_base(t).unwrap_or(t);
        if self.is_json_valued(t) {
            return Test::Generic; // what it holds, tested by lowering too
        }
        match self.cx.ty.kind(t) {
            // `0n` is falsy: tested by lowering (velt_vir truthy.rs), as a type parameter is.
            TyKind::Adt(..) if self.cx.is_bigint_ty(t) => Test::Generic,
            TyKind::Int(_) => Test::Int,
            TyKind::Float(_) => Test::Float,
            TyKind::Str => Test::Str,
            TyKind::Option(p, _) => Test::Option(*p),
            TyKind::Adt(d, _) => {
                let d = *d;
                match self.cx.enum_info(d) {
                    Some(e) if e.is_union => Test::Union,
                    Some(e) if e.variants.iter().all(|v| v.payload.is_empty()) => Test::Enum(d),
                    Some(_) => Test::Rejected,
                    None => Test::Object,
                }
            }
            // Chosen per instance by lowering, like a type parameter's (a deferred type may be
            // a string or a number there).
            TyKind::Param(_) | TyKind::Op(..) => Test::Generic,
            TyKind::Unit | TyKind::Result(..) | TyKind::Simd(_) => Test::Rejected,
            _ => Test::Object,
        }
    }

    /// Can a value of type `t` not be tested (also as the payload of a nullable)?
    fn rejected(&mut self, t: TyId) -> bool {
        match self.test_of(t) {
            Test::Rejected => true,
            Test::Option(p) => self.test_of(p) == Test::Rejected,
            _ => false,
        }
    }

    fn compare(&self, op: BinOp, lhs: hir::Expr, rhs: hir::Expr) -> hir::Expr {
        let span = lhs.span;
        let kind = H::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        };
        self.mk(kind, self.cx.ty.bool_, span)
    }

    fn bool_const(&self, b: bool, span: Span) -> hir::Expr {
        self.mk(H::Lit(hir::Lit::Bool(b)), self.cx.ty.bool_, span)
    }

    /// `x != 0 && x == x`: `x` is neither `0`, `-0` nor `NaN` (evaluated once).
    fn float_truthy(&mut self, h: hir::Expr) -> hir::Expr {
        let h = self.unbrand(h);
        let (ty, span) = (h.ty, h.span);
        let mut stmts = vec![];
        let x = if matches!(h.kind, H::Local(..)) {
            h
        } else {
            let mut h = h;
            self.force_move(&mut h);
            let t = self.new_local("<truthy>", ty, false, span, LocalKind::Temp);
            stmts.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: t,
                    init: Some(h),
                },
                span,
            });
            self.mk(H::Local(t, UseMode::Copy), ty, span)
        };
        let zero = self.mk(H::Lit(hir::Lit::Float(0.0)), ty, span);
        let nonzero = self.compare(BinOp::NotEq, x.clone(), zero);
        let not_nan = self.compare(BinOp::Eq, x.clone(), x);
        let kind = H::Logical {
            op: hir::LogicOp::And,
            lhs: Box::new(nonzero),
            rhs: Box::new(not_nan),
        };
        let both = self.mk(kind, self.cx.ty.bool_, span);
        self.with_temps_value(stmts, both)
    }

    /// `Truthy(x)` on a value of a type parameter (an expression is first held in a temporary,
    /// which the test borrows).
    fn generic_truthy(&mut self, h: hir::Expr) -> hir::Expr {
        let (ty, span) = (h.ty, h.span);
        let b = self.cx.ty.bool_;
        if crate::body::places::is_place(&h) {
            return self.intrinsic(Intrinsic::Truthy, vec![h], b, span);
        }
        let mut h = h;
        self.force_move(&mut h);
        let t = self.new_local("<truthy>", ty, false, span, LocalKind::Temp);
        let stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Let {
                local: t,
                init: Some(h),
            },
            span,
        }];
        let x = self.mk(H::Local(t, UseMode::Borrow), ty, span);
        let test = self.intrinsic(Intrinsic::Truthy, vec![x], b, span);
        self.with_temps_value(stmts, test)
    }

    /// `match (h) { x => <x is truthy>, null => false }` for a `T | null` value.
    fn option_truthy(&mut self, h: hir::Expr, payload: TyId) -> hir::Expr {
        let span = h.span;
        match self.test_of(payload) {
            Test::Object => return self.null_test(h, false, span),
            Test::Rejected => {
                self.report_condition(&h);
                return self.error_expr(span);
            }
            _ => {}
        }
        let (l, mode) = self.option_binding(&h, payload, "<truthy>", false);
        // A moved-in payload is owned by the binding, which the test only reads.
        let read = match mode {
            UseMode::Move => UseMode::Borrow,
            m => m,
        };
        let x = self.mk(H::Local(l, read), payload, span);
        let body = self.truthy(x);
        let hty = h.ty;
        let some = self.pat(P::Binding(l, mode), payload, span);
        let arms = vec![
            hir::Arm {
                pat: self.present_pat(some, hty, span),
                guard: None,
                body,
            },
            hir::Arm {
                pat: self.nothing_pat(hty, span),
                guard: None,
                body: self.bool_const(false, span),
            },
        ];
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        self.mk(kind, self.cx.ty.bool_, span)
    }

    /// An enum value is falsy when its member's value is `0` or `""`.
    fn enum_truthy(&mut self, h: hir::Expr, d: DefId) -> hir::Expr {
        let falsy: Vec<u32> = self
            .cx
            .enum_info(d)
            .map(|e| {
                e.variants
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| match &v.str_value {
                        Some(s) => s.is_empty(),
                        None => v.discriminant == 0,
                    })
                    .map(|(i, _)| i as u32)
                    .collect()
            })
            .unwrap_or_default();
        if falsy.is_empty() {
            return self.then_const(h, true);
        }
        let (hty, span) = (h.ty, h.span);
        let mut arms: Vec<hir::Arm> = falsy
            .into_iter()
            .map(|variant| hir::Arm {
                pat: self.pat(
                    P::Variant {
                        def: d,
                        variant,
                        args: vec![],
                    },
                    hty,
                    span,
                ),
                guard: None,
                body: self.bool_const(false, span),
            })
            .collect();
        arms.push(hir::Arm {
            pat: self.pat(P::Wildcard, hty, span),
            guard: None,
            body: self.bool_const(true, span),
        });
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        self.mk(kind, self.cx.ty.bool_, span)
    }

    /// `h` evaluated for its effects (a place is not), then the constant `c`.
    pub(super) fn then_const(&mut self, h: hir::Expr, c: bool) -> hir::Expr {
        let span = h.span;
        let value = self.bool_const(c, span);
        self.after_effects(h, value)
    }

    /// `{ h; value }`; just `value` when evaluating `h` has no effect.
    pub(super) fn after_effects(&mut self, h: hir::Expr, value: hir::Expr) -> hir::Expr {
        if crate::ctor_reads::folds_away(self.cx, &h) || matches!(h.kind, H::Lit(_)) {
            return value;
        }
        let span = h.span;
        let stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Expr(h),
            span,
        }];
        self.with_temps_value(stmts, value)
    }

    /// `!operand`.
    pub(crate) fn not_expr(&mut self, operand: &ast::Expr, span: Span) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let inner = self.only_tested(operand, |s| s.test_operand(operand, Some(b), Want::Borrow));
        if self.rejected(inner.ty) {
            self.report_condition(&inner);
            return self.error_expr(span);
        }
        self.array_used_in_place(&inner);
        let inner = self.truthy(inner);
        let kind = H::Unary {
            op: hir::UnOp::Not,
            expr: Box::new(inner),
        };
        self.mk(kind, b, span)
    }

    /// `lhs && rhs` / `lhs || rhs`.
    pub(crate) fn logical(
        &mut self,
        op: ast::BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let is_and = op == ast::BinaryOp::And;
        // `a || b || c` is `a || (b || c)`, the same value: the inner chain gets the expected
        // type, and each left side is one operand, narrowed as it is tested (#3370).
        if let ast::ExprKind::Binary {
            op: inner,
            lhs: a,
            rhs: m,
        } = &super::object_builtins::strip_parens(lhs).kind
        {
            // An `xs[i]` in the middle is tested where it is read (`past_end`).
            let middle = super::past_end::is_element(m);
            if *inner == op && (exp.is_some_and(|e| e != b) || exp.is_none() && middle && !is_and) {
                let right = ast::Expr {
                    kind: ast::ExprKind::Binary {
                        op,
                        lhs: m.clone(),
                        rhs: Box::new(rhs.clone()),
                    },
                    span: m.span.to(rhs.span),
                    ..rhs.clone()
                };
                return self.logical(op, a, &right, exp, want, span);
            }
        }
        // The right side of `false && e` / `true || e` never runs; the left one is constant
        // (`dead_code.rs`).
        if !self.in_dead_code() && crate::body::dead_code::const_bool(lhs) == Some(!is_and) {
            return self.dead_if(true, |s| s.logical(op, lhs, rhs, exp, want, span));
        }
        let (when_true, when_false) = self.narrowing(lhs);
        // The right side runs when the left one is truthy (`&&`) / falsy (`||`).
        let facts = if is_and { when_true } else { when_false };
        // No `bool` hint unless one is expected: `a && a.b && a.b.c` chains values.
        let hint = (exp.filter(|t| *t == b)).or_else(|| self.bool_element(is_and, lhs, exp));
        // `v && x` is `v`'s own `null` in Node (`cast_null.rs`).
        self.null_kept_by_and = is_and && hint.is_none();
        self.left_asks(is_and, lhs, exp, span);
        // `u && u.length` with `u` a copy of a place that may have been cleared since its test
        // is what the test left (`await_cleared`), as `u?.length` is.
        let left = is_and && exp.is_none() && self.is_awaited_copy(lhs) && self.narrowed_copy(lhs);
        let l = self.only_tested(lhs, |s| match left {
            true => s.payload_expr(lhs, None, Want::Borrow),
            false => s.chain_operand(lhs, |s| s.test_operand(lhs, hint, Want::Borrow)),
        });
        self.null_kept_by_and = false;
        if self.rejected(l.ty) {
            self.report_condition(&l);
            self.scoped(&facts, |s| s.expr(rhs, None, Want::Borrow));
            return self.error_expr(span);
        }
        if exp == Some(b) {
            self.array_used_in_place(&l);
            let l = self.truthy(l);
            let r = self.scoped(&facts, |s| s.cond(rhs));
            return self.logic_op(is_and, l, r, span);
        }
        let l = match left {
            true => l,
            false => renullable_object(self, l),
        };
        if self.cx.ty.core(l.ty) == Some(self.cx.ty.never) {
            // `r` is always `null` or `undefined` (a variable holding a `void` result): `r || x`
            // is `x`, after `r`, and `r && x` is `r`.
            let r = self.scoped(&facts, |s| s.expr(rhs, exp, Want::Move));
            return match is_and {
                true => l,
                false => self.after_effects(l, r),
            };
        }
        let test = self.test_of(l.ty);
        if let Test::Option(p) = test {
            if self.test_of(p) == Test::Object {
                return if is_and {
                    // `a && b` is `b` or `a`'s nothing: `a` is only tested.
                    self.array_used_in_place(&l);
                    self.and_value(l, rhs, exp, &facts, span)
                } else {
                    self.nullish_checked(l, rhs, exp, span)
                };
            }
        }
        // `n || 5`: an untyped number takes the left side's number type.
        let value_ty = match test {
            Test::Option(p) => p,
            _ => l.ty,
        };
        // A literal type's number (`n: 0 | 1`) is a `number` beside an untyped one (#3370).
        let literal = self.cx.widened(value_ty) != value_ty;
        let value_ty = self.cx.widened(value_ty);
        let rhint = match exp {
            Some(e) => Some(e),
            None if super::ops::untyped(rhs) && self.cx.ty.is_numeric(value_ty) => {
                Some(if literal { self.cx.ty.f64 } else { value_ty })
            }
            // `s || null`: a `null` alone, as an `undefined` is one.
            None if super::matching::nothing_lit(rhs) == Some(hir::Nothing::Null) => {
                Some(self.cx.ty.null_alone())
            }
            None => None,
        };
        if test == Test::Object && !is_and {
            // Always truthy: `a || b` is `a`; `b` is checked but never runs. `a` is used as its
            // user wants it, like `(a)`: taken over only by a user that keeps the value. One
            // that reads it where it is (`(a || b).length`, an argument that is borrowed)
            // leaves `a` its owner's, who drops it.
            let r = self.scoped(&facts, |s| s.expr(rhs, Some(l.ty), Want::Move));
            let e = self.object_or(l, r, want, span);
            return match want != Want::Move && is_nullish(lhs) {
                true => self.value_of_its_own(e),
                false => e,
            };
        }
        let r = self.scoped(&facts, |s| s.expr(rhs, rhint, Want::Move));
        if test == Test::Object {
            // `a && b` on an object is `b`, after `a`, which is only tested.
            self.array_used_in_place(&l);
            return self.object_and(l, r);
        }
        let bool_left = test == Test::Bool || matches!(test, Test::Option(p) if p == b);
        if bool_left && (r.ty == b || self.test_of(r.ty) == Test::Bool) {
            let l = self.truthy(l);
            let r = self.coerce(r, b);
            return self.logic_op(is_and, l, r, span);
        }
        self.operand_value(is_and, (lhs, l), (rhs, r), exp, span)
    }

    pub(super) fn logic_op(
        &self,
        is_and: bool,
        l: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let op = if is_and { LogicOp::And } else { LogicOp::Or };
        let kind = H::Logical {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        };
        self.mk(kind, self.cx.ty.bool_, span)
    }

    /// `a || b` / `a && b` returning an operand: `{ const t = a; t ? t : b }` /
    /// `{ const t = a; t ? b : t }` (`b` already checked; `t` is `a` itself when that is a
    /// variable of a copied type).
    fn operand_value(
        &mut self,
        is_and: bool,
        (lhs, l): (&ast::Expr, hir::Expr),
        (rhs, r): (&ast::Expr, hir::Expr),
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let (lty, lspan) = (l.ty, l.span);
        let copy = self.cx.is_copy(lty);
        let mut stmts = vec![];
        let (read, take) = if copy && matches!(l.kind, H::Local(..)) {
            (l.clone(), l)
        } else {
            let mut l = l;
            self.force_move(&mut l);
            let missing = self.only_missing(&l) && !self.holds_group(&l);
            let t = self.new_local("<operand>", lty, false, lspan, LocalKind::Temp);
            let l = self.group_temp(t, l, &mut stmts);
            self.note_std_ints(t, &l);
            if missing {
                (self.f.index_reads).insert(t, vec![super::index_locals::Held::ALWAYS]);
            }
            stmts.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: t,
                    init: Some(l),
                },
                span: lspan,
            });
            let (rm, tm) = if copy {
                (UseMode::Copy, UseMode::Copy)
            } else {
                (UseMode::Borrow, UseMode::Move)
            };
            (
                self.mk(H::Local(t, rm), lty, lspan),
                self.mk(H::Local(t, tm), lty, lspan),
            )
        };
        let cond = self.truthy(read);
        let left = match self.present_payload(lty) {
            // A truthy `T | null` is not `null`.
            Some(p) if !is_and => {
                let base = match take.kind {
                    H::Local(t, _) => self.mk(H::Local(t, UseMode::Borrow), lty, lspan),
                    _ => take,
                };
                let mode = self.use_mode(p, Want::Move);
                self.unwrap_present(base, mode, lspan)
            }
            _ => take,
        };
        // The left side is the value only when truthy (`||`) / falsy (`&&`): a union with a falsy
        // literal member is then only some members (`s || "c"` with `s: "" | "a"` is `"a" | "c"`).
        let left = self.narrow_operand(left, !is_and);
        let left = self.boolean_operand(left, !is_and, exp);
        let left = match is_and {
            true => left,
            false => self.truthy_and(lhs, left),
        };
        let (left, r) = match exp {
            None if super::ops::untyped(rhs) => self.number_operand(left, r),
            // `n || d` with `d: number`: the integer literal type is that `number` too.
            _ if r.ty == self.cx.ty.f64 => (self.int_literal_as_number(left), r),
            _ => (left, r),
        };
        // An `any` on the right makes the value an `any`, as for a conditional (`any_arms`): `s ||
        // o.name` with `s: string` is `o.name` as it is, a number or `undefined` too (#5458).
        let r = self.any_right(left.ty, r, rhs);
        let (left, r, any) = self.any_logical_join(is_and, left, r);
        let (then, els) = if is_and { (r, left) } else { (left, r) };
        let (then, els, ty) = match any {
            Some(any) => (then, els, any),
            None => self.join_operands(then, els, exp, span),
        };
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let e = self.mk(kind, ty, span);
        self.with_temps_value(stmts, e)
    }

    /// `a || 5` / `a && 5` with no expected type: the unannotated integer is a `number`, as in
    /// TypeScript, unless `a` is an integer variable; an integer literal type `a` (`n: 0 | 1`)
    /// becomes a `number` with it, so the result is one (`(n || 7) / 2` is `3.5`, #3370).
    fn number_operand(&mut self, left: hir::Expr, r: hir::Expr) -> (hir::Expr, hir::Expr) {
        let ty = &self.cx.ty;
        if ty.is_int(left.ty) {
            return (left, r);
        }
        let f64 = self.cx.ty.f64;
        let r = match self.cx.ty.is_int(r.ty) {
            true => self.coerce(r, f64),
            false => r,
        };
        if r.ty != f64 {
            return (left, r);
        }
        let left = self.int_literal_as_number(left);
        (left, r)
    }

    /// A value of an integer literal type (`1`) as the `number` constant it denotes; anything
    /// else as it is.
    pub(super) fn int_literal_as_number(&mut self, h: hir::Expr) -> hir::Expr {
        match self.cx.lit_value(h.ty) {
            Some(hir::LitValue::Int(_, n)) => {
                let v = hir::LitValue::Float(hir::FloatTy::F64, (n as f64).to_bits());
                self.lit_to_base(h, &v)
            }
            _ => h,
        }
    }

    /// The type of `a || b` / `a && b` from its two possible values: theirs when one converts
    /// to the other, else the expected type, else their union (TypeScript's `number | string`).
    fn join_operands(
        &mut self,
        t: hir::Expr,
        f: hir::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> (hir::Expr, hir::Expr, TyId) {
        if t.ty == f.ty || self.cx.ty.is_bottom(f.ty) {
            let ty = t.ty;
            return (t, f, ty);
        }
        if self.cx.ty.is_bottom(t.ty) {
            let ty = f.ty;
            return (t, f, ty);
        }
        let (t, f, joined) = self.any_join(t, f, exp);
        if let Some(ty) = joined {
            return (t, f, ty);
        }
        let (t, f) = self.iterator_join(t, f);
        // Each conversion is tried on a copy: a failed one may give back a changed operand (a
        // literal no longer written as one), which then no longer converts to `exp` (#3370).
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
        if let Some(e) = exp.filter(|e| *e != self.cx.ty.error) {
            let t = self.coerce(t, e);
            let f = self.coerce(f, e);
            return (t, f, e);
        }
        self.union_join(t, f, span)
    }

    /// Two values of different types where one is an `any`, where an `any` (or `unknown`) is
    /// expected (a `: any` result such as a proxy `get` trap, annotation, variable or parameter):
    /// values of that `any`, as TypeScript types `c ? 99 : t[k]` and `n || t[k]` (`number | any`
    /// is `any`). Converted to the other value's type instead, the `any` would stop where it holds
    /// something else. The type is `None` when no `any` is expected, neither value is one, or the
    /// other value does not convert to it. Elsewhere the `any` still converts to the other
    /// value's type: operators and built-in methods through an `any` are not supported yet
    /// (#924), so `(c ? 1 : a) + 1` and `(s ?? a).trim()` need the typed value.
    pub(crate) fn any_join(
        &mut self,
        t: hir::Expr,
        f: hir::Expr,
        exp: Option<TyId>,
    ) -> (hir::Expr, hir::Expr, Option<TyId>) {
        if !exp.is_some_and(|e| self.cx.dynamic(e).is_some()) {
            return (t, f, None);
        }
        match (self.is_any(t.ty), self.is_any(f.ty)) {
            (false, true) => {
                let ft = f.ty;
                match self.try_coerce(t, ft) {
                    Ok(t) => (t, f, Some(ft)),
                    Err(t) => (t, f, None),
                }
            }
            (true, false) => {
                let tt = t.ty;
                match self.try_coerce(f, tt) {
                    Ok(f) => (t, f, Some(tt)),
                    Err(f) => (t, f, None),
                }
            }
            _ => (t, f, None),
        }
    }

    /// Is `ty` an `any` (not an `unknown`)?
    pub(crate) fn is_any(&self, ty: TyId) -> bool {
        self.cx.dynamic(ty) == Some(crate::any::Dynamic::Any)
    }

    /// Two values of different types (neither converts to the other) as values of their union,
    /// as TypeScript types `a || b` and `c ? a : b` (`number | string`).
    pub(crate) fn union_join(
        &mut self,
        t: hir::Expr,
        f: hir::Expr,
        span: Span,
    ) -> (hir::Expr, hir::Expr, TyId) {
        let (wt, wf) = (self.cx.widened(t.ty), self.cx.widened(f.ty));
        let u = self.cx.union_of(&[wt, wf], false, span);
        let t = self.coerce(t, u);
        let f = self.coerce(f, u);
        (t, f, u)
    }

    /// `f` in a new scope where `facts` hold.
    pub(super) fn scoped<R>(&mut self, facts: &[Fact], f: impl FnOnce(&mut Self) -> R) -> R {
        self.push_scope();
        facts.iter().for_each(|x| self.narrow(x));
        let r = f(self);
        self.pop_scope();
        r
    }

    /// `a && b` on a nullable object `a`: `b` (narrowed by `a`), or the nothing `a` is. The type
    /// is `b`'s with the nothings of `a`, so `null` and `undefined` stay apart.
    fn and_value(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        when_true: &[Fact],
        span: Span,
    ) -> hir::Expr {
        // `a && null`: a `null` alone, whose type nothing else gives.
        let hint = match nothing_word(rhs) {
            Some("null") => Some(self.cx.ty.null_alone()),
            Some(_) => None,
            None => exp.filter(|e| self.cx.ty.core(*e).is_some()),
        };
        let r = self.scoped(when_true, |f| f.expr(rhs, hint, Want::Move));
        if r.ty == self.cx.ty.error {
            return r;
        }
        let sty = s.ty;
        let missing = (self.cx.ty.nothing_of(sty)).expect("ICE: nullable `&&` operand");
        let ty = self.type_or_nothing(r.ty, missing);
        let body = self.beside_nothing(r, ty);
        let payload = self
            .present_payload(sty)
            .expect("ICE: nullable `&&` operand");
        let any = self.pat(P::Wildcard, payload, span);
        let mut arms = vec![hir::Arm {
            pat: self.present_pat(any, sty, span),
            guard: None,
            body,
        }];
        for n in missing.each() {
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, sty, span),
                guard: None,
                body: self.nothing_beside(n, ty, span),
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, ty, span)
    }
}

/// Is the one value of a literal type truthy?
fn lit_truthy(v: &LitValue) -> bool {
    match v {
        LitValue::Str(s) => !s.is_empty(),
        LitValue::Int(_, n) => *n != 0,
        LitValue::Float(_, bits) => {
            let f = f64::from_bits(*bits);
            f != 0.0 && !f.is_nan()
        }
        LitValue::Bool(b) => *b,
    }
}

/// A narrowed nullable object (read as its payload) is used as the nullable value itself by
/// `&&` / `||`, so `user && user.name` keeps the type `string | null` it has without the
/// narrowing.
fn renullable_object(cx: &mut FnCx<'_, '_>, h: hir::Expr) -> hir::Expr {
    if !matches!(h.kind, H::UnwrapSome(..)) || cx.test_of(h.ty) != Test::Object {
        return h;
    }
    match h.kind {
        H::UnwrapSome(base, _) => *base,
        _ => unreachable!("ICE: checked above"),
    }
}
