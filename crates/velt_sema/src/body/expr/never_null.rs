//! `x == null`, `x != null` and `x ?? d` on a value whose type has no `null` (a defensive test
//! on a value that came from a cast or another module; TypeScript accepts all three). The value
//! is still evaluated; the test is then constant (`== null` is `false`) and `d` is never
//! evaluated, as in JavaScript for a value that is not nullish.
//!
//! An element read of an array, a string or a typed array (`xs[i]`) is the exception:
//! JavaScript reads `undefined` past the end (`normalize(c)[0] ?? empty()`), where Velt's
//! `xs[i]` panics (a string's gives `""`, str_index.rs). Its test checks the index instead (`i >= 0 && i <
//! xs.length`), so the result is the one Node gives.
//!
//! And `x ?? d` on a value that is nothing else: `d`.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E};

use crate::body::places::{is_path, is_place, set_place_mode};
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `s ?? rhs` where `s` is `null` or `undefined` alone (an option of `never`): `rhs`, after
    /// `s` is evaluated.
    pub(super) fn always_nullish(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let hint = exp.filter(|_| !super::ops::untyped(rhs));
        let d = self.expr(rhs, hint, Want::Move);
        if matches!(s.kind, H::Lit(_) | H::Local(..)) {
            return d;
        }
        let ty = d.ty;
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(s),
                span,
            }],
            value: Some(Box::new(d)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// `s ?? rhs` where `s` (checked from `lhs`) is never null: `s`, or for an array element
    /// read, the element when the index is in bounds and `rhs` otherwise. `exp` is the type
    /// expected of the result, `want` how its user takes it: one that only reads it
    /// (`(s ?? rhs).length`) gets a value it drops ([`Self::value_of_its_own`], #6162), one that
    /// only tests it (`tested_nullish`) the places.
    pub(super) fn never_null_nullish(
        &mut self,
        lhs: &ast::Expr,
        s: hir::Expr,
        rhs: &ast::Expr,
        (exp, want): (Option<TyId>, Want),
        span: Span,
    ) -> hir::Expr {
        let ty = s.ty;
        let tested = self.tested_nullish == Some(span);
        if let Some((stmts, cond, read)) = self.element_test(lhs) {
            if self.another_default(rhs, ty) {
                let element = self.element_as_option(&cond, &read, ty, span);
                let e = self.nullish_checked(element, rhs, exp, span);
                return self.with_temps_value(stmts, e);
            }
            // `(xs[i] ?? xs[j]) || d` (`past_end`).
            let ty = match self.value_asked(rhs)
                && !self
                    .cx
                    .ty
                    .nothing_of(ty)
                    .is_some_and(hir::Nothing::has_undefined)
            {
                true => self.cx.ty.option_of(ty, hir::Nothing::Undefined),
                false if ty == self.cx.ty.str_ => self.group_default(rhs).unwrap_or(ty),
                false => ty,
            };
            let ast = mk(
                E::Cond {
                    cond: Box::new(cond),
                    then: Box::new(read),
                    els: Box::new(rhs.clone()),
                },
                span,
            );
            let e = self.expr(&ast, Some(ty), Want::Move);
            let e = self.coerce(e, ty);
            return self.with_temps_value(stmts, e);
        }
        // `rhs` is checked but never runs: `s` is not nullish. A `null` there (`(n as Node) ??
        // null`, typed `Node | null` in TypeScript) has nothing to check.
        let d = (!crate::body::narrow::only_nothings(rhs))
            .then(|| self.expr(rhs, Some(ty), Want::Move));
        let mut s = s;
        if is_place(&s) {
            // A variable gives its value away on its last use, and shares it before.
            let given = want == Want::Move || !tested && matches!(s.kind, hir::ExprKind::Local(..));
            let mode = match given {
                true => self.use_mode(ty, Want::Move),
                false => self.use_mode(ty, Want::Borrow),
            };
            set_place_mode(&mut s, mode);
        }
        // Except on a field a constructor may leave unset, where `d` (of the field's type) is the
        // value then.
        let e = match d {
            Some(d) if d.ty == ty => self.unset_nullish(s, d, span),
            // One that converts to it (`ro ?? [6]` on a `readonly number[]`) is of its type.
            Some(d) => match self.try_coerce(d, ty) {
                Ok(d) => self.unset_nullish(s, d, span),
                Err(d) => {
                    // Printed (`console.log(l ?? "none")`): as a value of any type.
                    let exp = match exp {
                        None if self.printed_arg == Some(span) => self.any_ty(),
                        e => e,
                    };
                    self.other_default(s, d, exp)
                }
            },
            None => s,
        };
        match want == Want::Move || tested {
            true => e,
            false => self.value_of_its_own(e),
        }
    }

    /// `f`, which checks `e` for a user that only tests it (`tested_nullish`).
    pub(in crate::body) fn only_tested<R>(
        &mut self,
        e: &ast::Expr,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let outer = (self.tested_nullish).replace(super::object_builtins::strip_parens(e).span);
        let r = f(self);
        self.tested_nullish = outer;
        r
    }

    /// `e` as a value of its own for a user that only reads it: code that runs meanwhile may give
    /// the variable or the field another one (`(this.items ?? []).forEach(() => { this.items =
    /// []; })`), or change it, as with any other call's result.
    pub(super) fn value_of_its_own(&mut self, mut e: hir::Expr) -> hir::Expr {
        let (ty, span) = (e.ty, e.span);
        if self.cx.is_copy(ty) {
            return e;
        }
        if let hir::ExprKind::If { then, els, .. } = &mut e.kind {
            // Lowering may take a branch as the whole expression (velt_vir `known_branch.rs`).
            for branch in [then, els] {
                let b = std::mem::replace(&mut **branch, self.error_expr(span));
                **branch = self.value_of_its_own(b);
            }
            return e;
        }
        if !matches!(e.kind, hir::ExprKind::Local(_, hir::UseMode::Move)) {
            return self.share_if_place(e);
        }
        let (l, mode) = self.option_binding(&e, ty, "<nullish>", true);
        let arms = vec![hir::Arm {
            pat: self.pat(hir::PatKind::Binding(l, mode), ty, span),
            guard: None,
            body: self.mk(hir::ExprKind::Local(l, mode), ty, span),
        }];
        let scrutinee = Box::new(e);
        self.mk(hir::ExprKind::Match { scrutinee, arms }, ty, span)
    }

    /// `s ?? d` with `d` of another type than `s`, which TypeScript types as `s`'s type: `s`.
    /// Where `s` is an array that may be the `undefined` box of an unset field and the expected
    /// type holds both (`l ?? "none"` given to `console.log`, or stored as `number[] |
    /// string`), `d` where `s` is the box, as JavaScript gives (maybe_undefined.rs).
    fn other_default(&mut self, s: hir::Expr, d: hir::Expr, exp: Option<TyId>) -> hir::Expr {
        let Some(e) = exp.filter(|e| *e != s.ty && *e != self.cx.ty.error) else {
            return s;
        };
        let span = s.span;
        let Some(test) = self.maybe_undefined_test(&s, span) else {
            return s;
        };
        let (Ok(cs), Ok(cd)) = (self.try_coerce(s.clone(), e), self.try_coerce(d, e)) else {
            return s;
        };
        let kind = hir::ExprKind::If {
            cond: Box::new(test),
            then: Box::new(cd),
            els: Box::new(cs),
        };
        self.mk(kind, e, span)
    }

    /// `s ?? rhs` where `s` is a type parameter's value (or a union with one, `param_shaped`):
    /// tested for the instantiated type (`T = number | null` may hold `null`). A default that
    /// does not convert to `s`'s type gives their union (`x ?? "d"` on a `T | Mod<T>`).
    pub(super) fn param_nullish(&mut self, s: hir::Expr, rhs: &ast::Expr, span: Span) -> hir::Expr {
        let d = self.expr(rhs, Some(s.ty), Want::Move);
        self.nothing_default(s, d, span)
    }

    /// `s`, or `d` (checked) where `s` is a nothing, tested in lowering (`IsNullish`).
    pub(super) fn nothing_default(
        &mut self,
        mut s: hir::Expr,
        d: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let (ty, b) = (s.ty, self.cx.ty.bool_);
        // A field (`o.v ?? d`) is borrowed: moved out, it would be owned by no arm, and the
        // default's branch, which does not use it, would leak it.
        let field = is_place(&s) && !matches!(s.kind, hir::ExprKind::Local(..));
        let (l, mode) = self.option_binding(&s, ty, "<nullish>", !field);
        if mode == hir::UseMode::Move {
            self.force_move(&mut s);
        }
        let bound = self.mk(hir::ExprKind::Local(l, hir::UseMode::Borrow), ty, span);
        let test = self.intrinsic(hir::Intrinsic::IsNullish, vec![bound], b, span);
        let v = self.mk(hir::ExprKind::Local(l, mode), ty, span);
        let (v, d, rty) = self.nullish_join(v, d, ty, None);
        if rty == self.cx.ty.error {
            return self.error_expr(span);
        }
        let kind = hir::ExprKind::If {
            cond: Box::new(test),
            then: Box::new(d),
            els: Box::new(v),
        };
        let arms = vec![hir::Arm {
            pat: self.pat(hir::PatKind::Binding(l, mode), ty, span),
            guard: None,
            body: self.mk(kind, rty, span),
        }];
        let kind = hir::ExprKind::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, rty, span)
    }

    /// `s == null` (`is_eq`) / `s != null` where `s` (checked from `other`) is never null or
    /// undefined: `s` evaluated, then constant, except an array element read past the end, which
    /// is `undefined` (`holds`: the test is one `undefined` passes, not `=== null`).
    pub(super) fn never_null_compare(
        &mut self,
        other: &ast::Expr,
        s: hir::Expr,
        (holds, is_eq): (bool, bool),
        span: Span,
    ) -> hir::Expr {
        if let Some((stmts, cond, _)) = self.element_test(other) {
            if !holds {
                let c = self.expr(&cond, Some(self.cx.ty.bool_), Want::Move);
                let e = self.constant_test(c, !is_eq, span);
                return self.with_temps_value(stmts, e);
            }
            let ast = if is_eq {
                mk(
                    E::Unary {
                        op: ast::UnaryOp::Not,
                        expr: Box::new(paren(cond)),
                    },
                    span,
                )
            } else {
                cond
            };
            let e = self.expr(&ast, Some(self.cx.ty.bool_), Want::Move);
            return self.with_temps_value(stmts, e);
        }
        self.constant_test(s, !is_eq, span)
    }

    /// `lhs ?? rhs` where `lhs`, checked as `s`, is of a type that may hold a nothing
    /// (`may_hold_nothing`). For an element read `a[k]` it is `rhs` past the end too.
    pub(super) fn nothing_nullish(
        &mut self,
        lhs: &ast::Expr,
        s: hir::Expr,
        rhs: &ast::Expr,
        (exp, want): (Option<TyId>, Want),
        span: Span,
    ) -> hir::Expr {
        let Some((stmts, cond, read)) = self.element_test(lhs) else {
            return self.unset_param_nullish(s, rhs, span);
        };
        if !self.uses_proxy() {
            // No value is one: the test of the index alone.
            return self.never_null_nullish(lhs, s, rhs, (exp, want), span);
        }
        // The element as a `T | undefined`, which is `undefined` for either.
        let element = self.element_as_option(&cond, &read, s.ty, span);
        let e = self.nullish_checked(element, rhs, exp, span);
        self.with_temps_value(stmts, e)
    }

    /// `e == null` and the like (`null_compare_test`'s `word`, `strict` and `is_eq`) where `e`,
    /// checked as `s`, is of a type that may hold a nothing. An element read `a[k]` is
    /// `undefined` past the end.
    pub(super) fn nothing_compare(
        &mut self,
        e: &ast::Expr,
        s: hir::Expr,
        (word, strict, is_eq): (&str, bool, bool),
        span: Span,
    ) -> hir::Expr {
        let Some((stmts, cond, read)) = self.element_test(e) else {
            return self.null_compare_test(s, word, strict, is_eq, span);
        };
        let b = self.cx.ty.bool_;
        let cond = self.expr(&cond, Some(b), Want::Move);
        let read = self.expr(&read, None, Want::Borrow);
        let past = !(strict && word == "null");
        let kind = hir::ExprKind::If {
            cond: Box::new(cond),
            then: Box::new(self.null_compare_test(read, word, strict, is_eq, span)),
            els: Box::new(self.bool_lit(past == is_eq, span)),
        };
        let test = self.mk(kind, b, span);
        self.with_temps_value(stmts, test)
    }

    /// For `e` an element read `a[k]` of an array, a string or a typed array (checked as `s`,
    /// [`reads_past_end`](Self::reads_past_end)): the statements binding `a` and `k`
    /// to temporaries where reading them again could differ, the test `k >= 0 && k < a.length`
    /// and the read `a[k]`, all in terms of those.
    pub(super) fn element_test(
        &mut self,
        e: &ast::Expr,
    ) -> Option<(Vec<hir::Stmt>, ast::Expr, ast::Expr)> {
        let mut e = e;
        while let E::Paren(inner) = &e.kind {
            e = inner;
        }
        let E::Index {
            object,
            index,
            more,
            optional: false,
        } = &e.kind
        else {
            return None;
        };
        if !more.is_empty() {
            return None;
        }
        // What is indexed, and by what (checked again below: errors are reported there).
        let mark = self.cx.diags.len();
        let base = self.expr(object, None, Want::Borrow);
        let key = self.expr(index, None, Want::Borrow).ty;
        self.cx.diags.truncate(mark);
        let key = self.cx.widened(key);
        // A type parameter reads as its class bound (`T extends RegExpMatch`).
        let bounded = self.class_bound(base.ty).unwrap_or(base.ty);
        if !self.cx.ty.is_numeric(key) || !self.reads_past_end(bounded) {
            return None;
        }
        // The value tells of `s[1.5]`, not the bounds (`missing_untested`).
        if bounded == self.cx.ty.str_ && self.may_be_fraction(index) {
            return None;
        }
        let mut stmts = vec![];
        let arr = if is_path(&base) {
            (**object).clone()
        } else {
            let h = self.expr(object, None, Want::Move);
            self.temp_ident("#elems", h, &mut stmts)
        };
        let num = self.cx.ty.f64;
        let k = match &index.kind {
            E::Lit(_) | E::Ident(_) => (**index).clone(),
            _ => {
                let h = self.expr(index, Some(num), Want::Borrow);
                self.temp_ident("#index", h, &mut stmts)
            }
        };
        let sp = e.span;
        let bin = |op, lhs: ast::Expr, rhs: ast::Expr| {
            mk(
                E::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                sp,
            )
        };
        let zero = int(0, sp);
        let len = mk(
            E::Member {
                object: Box::new(arr.clone()),
                prop: ast::Ident {
                    name: "length".into(),
                    span: sp,
                },
                optional: false,
            },
            sp,
        );
        let below = bin(B::Lt, k.clone(), len);
        // A number written out has no sign, and a graphics card no `f64` to compare two of them in.
        let mut cond = match &k.kind {
            E::Lit(ast::Lit::Int { .. }) => below,
            _ => bin(B::And, bin(B::GtEq, k.clone(), zero.clone()), below),
        };
        // No element of a typed array is at a fraction.
        let literal = matches!(k.kind, E::Lit(ast::Lit::Int { .. }));
        if !literal && key == num && self.typed_array_receiver(bounded) {
            let rest = bin(B::Rem, k.clone(), int(1, sp));
            cond = bin(B::And, cond, bin(B::StrictEq, rest, zero.clone()));
        }
        // A match's group that did not take part reads `undefined` too (std's `RegExpMatch`,
        // whose `m[k]` is "" there): `… && a.group(k as usize) != null`.
        if self.is_regexp_match(base.ty) {
            let n = cast_to(k.clone(), "usize");
            let group = mk(
                E::Member {
                    object: Box::new(arr.clone()),
                    prop: ast::Ident {
                        name: "group".into(),
                        span: sp,
                    },
                    optional: false,
                },
                sp,
            );
            let call = mk(
                E::Call {
                    callee: Box::new(group),
                    type_args: vec![],
                    args: vec![n],
                    optional: false,
                },
                sp,
            );
            let null = mk(E::Lit(ast::Lit::Null), sp);
            cond = bin(B::And, cond, bin(B::NotEq, call, null));
        }
        let read = mk(
            E::Index {
                object: Box::new(arr),
                index: Box::new(k),
                optional: false,
                more: Vec::new(),
            },
            sp,
        );
        Some((stmts, cond, read))
    }

    /// Does an index read `x[k]` on a value of type `t` give `undefined` past the end in
    /// JavaScript: an array, a string, or an object with a `length` getter read by index (a
    /// typed array)?
    fn reads_past_end(&mut self, t: TyId) -> bool {
        if matches!(self.cx.ty.kind(t), TyKind::Array(_)) || t == self.cx.ty.str_ {
            return true;
        }
        self.resolve_method(t, "length")
            .is_some_and(|r| self.is_getter(&r))
    }

    /// `h` bound to a fresh temporary (a statement pushed to `stmts`), named in an identifier
    /// expression that refers to it.
    pub(super) fn temp_ident(
        &mut self,
        base: &str,
        h: hir::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> ast::Expr {
        let name = format!("{base}{}", self.f.locals.len());
        let span = h.span;
        self.bind_temp(&name, h, stmts);
        mk(E::Ident(ast::Ident { name, span }), span)
    }

    /// `(v as T) ?? rhs` of an `any` / `unknown` path `v` (`(vnode.dom as HostNode) ?? null`):
    /// `t == null ? rhs : (t as T)` with `t` holding `v`. JavaScript tests the value the assertion keeps, so a
    /// nullish `v` gives `rhs` instead of failing the assertion.
    pub(super) fn asserted_dynamic_nullish(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let lhs = super::object_builtins::strip_parens(lhs);
        let E::Cast { expr: inner, ty } = &lhs.kind else {
            return None;
        };
        if super::member::is_as_const(ty) || !super::method_value::is_path(inner) {
            return None;
        }
        let t = self.peek_ty(inner)?;
        self.cx.dynamic(t)?;
        // `v` is read once (a getter through the `any` runs once, as in Node): into a temporary
        // that the test and the assertion both read.
        self.push_scope();
        let mut stmts = vec![];
        let h = self.expr(inner, None, Want::Move);
        let id = self.temp_ident("#nullish", h, &mut stmts);
        let null = mk(E::Lit(ast::Lit::Null), span);
        let test = mk(
            E::Binary {
                op: B::Eq,
                lhs: Box::new(id.clone()),
                rhs: Box::new(null),
            },
            span,
        );
        let cast = mk(
            E::Cast {
                expr: Box::new(id),
                ty: ty.clone(),
            },
            lhs.span,
        );
        let cond = E::Cond {
            cond: Box::new(test),
            then: Box::new(rhs.clone()),
            els: Box::new(cast),
        };
        let out = self.expr(&mk(cond, span), exp, Want::Move);
        self.pop_scope();
        Some(self.with_temps_value(stmts, out))
    }

    /// Is `rhs`, checked where a `payload` is expected, never `null` or `undefined` (checked
    /// on its own, rolled back)?
    pub(super) fn never_nothing_with(&mut self, rhs: &ast::Expr, payload: TyId) -> bool {
        let t = self.trial_with(|s| s.expr(rhs, Some(payload), Want::Move).ty);
        t.is_some_and(|t| self.cx.ty.opt_payload(t).is_none() && !self.cx.ty.is_bottom(t))
    }

    /// Does `ty` hold neither `null` nor `undefined` (and is not an `any`)?
    pub(super) fn never_nullish(&self, ty: TyId) -> bool {
        self.cx.ty.opt_payload(ty).is_none()
            && !self.cx.ty.is_bottom(ty)
            && self.cx.dynamic(ty).is_none()
    }

    /// The `any` type of `s ?? rhs` (TypeScript's) when `s`, of type `sty`, may be nullish,
    /// `rhs` is a path of an `any` type and no other type is expected (#2065): `key ?? r.key`
    /// with `r: Record<string, any>` gives `r.key` itself, `undefined` too, where converting it
    /// to `key`'s type would stop the program.
    pub(super) fn any_default(
        &mut self,
        sty: TyId,
        rhs: &ast::Expr,
        exp: Option<TyId>,
    ) -> Option<TyId> {
        if self.cx.ty.opt_payload(sty).is_none() || self.cx.dynamic(sty).is_some() {
            return None;
        }
        if exp.is_some_and(|e| self.cx.dynamic(e).is_none()) {
            return None;
        }
        let rhs = super::object_builtins::strip_parens(rhs);
        let t = match &rhs.kind {
            // A method called on an `any` (`o.m()`) gives an `any`; a function called by its
            // name gives its result type.
            E::Call { callee, .. } => match &callee.kind {
                E::Member { object, .. } => self.peek_ty(object)?,
                E::Ident(_) => {
                    let f = self.peek_ty(callee)?;
                    match self.cx.ty.kind(f) {
                        TyKind::FnPtr { ret, .. } => *ret,
                        _ => return None,
                    }
                }
                _ => return None,
            },
            _ => self.peek_ty(rhs)?,
        };
        // Only an `any` or `unknown` holds the left side's nothing; `object ?? object` is an
        // `object` (the payload), through the checked path.
        matches!(
            self.cx.dynamic(t),
            Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
        )
        .then_some(t)
    }
}

/// Is `e` an `x ?? d`?
pub(super) fn is_nullish(e: &ast::Expr) -> bool {
    let e = super::object_builtins::strip_parens(e);
    matches!(e.kind, E::Binary { op: B::Nullish, .. })
}

fn mk(kind: E, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

fn paren(e: ast::Expr) -> ast::Expr {
    let span = e.span;
    mk(E::Paren(Box::new(e)), span)
}

/// `e as <name>`.
fn cast_to(e: ast::Expr, name: &str) -> ast::Expr {
    let span = e.span;
    let path = vec![ast::Ident {
        name: name.into(),
        span,
    }];
    let kind = ast::TypeExprKind::Named { path, args: vec![] };
    let ty = Box::new(ast::TypeExpr { kind, span });
    let expr = Box::new(e);
    mk(E::Cast { expr, ty }, span)
}

fn int(value: u128, span: Span) -> ast::Expr {
    let value = velt_common::U128::new(value);
    mk(
        E::Lit(ast::Lit::Int {
            value,
            suffix: None,
        }),
        span,
    )
}
