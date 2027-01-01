//! JS's conversion functions called as functions: `String(x)` writes any value as a template
//! literal part does (`${x}`), `Number(x)` converts a string (std's `Number`), a number or a
//! boolean, and `Boolean(x)` is the truthiness test of a condition.

use velt_common::Span;
use velt_syntax::ast;

use super::ctor_objects::{arrow_param, call_ident, ident_expr};
use super::setters::synth;
use crate::body::places::is_place;
use crate::body::{FnCx, Want};
use crate::hir::{self, Callee, DefId, ExprKind as H, Nothing, PatKind as P, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `String(x)`: the text of `x`, as `${x}` writes it (`String()` is `""`).
    pub(super) fn string_call(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        if !self.conversion_arity("String", args, span) {
            return self.error_expr(span);
        }
        let Some(a) = args.first() else {
            return self.str_lit("", span);
        };
        if is_null_lit(a) {
            return self.str_lit("null", span);
        }
        if super::optional_chain::in_optional_chain(super::object_builtins::strip_parens(a)) {
            self.asks_for_element(a);
        }
        let h = self.used_as_is(a, |s| {
            let shown = s.shown_cast_null(a, |s, e| s.expr(e, None, Want::Borrow));
            shown.unwrap_or_else(|| s.expr(a, None, Want::Borrow))
        });
        if self.reject_ptr_text(&h) {
            return self.error_expr(span);
        }
        let part = self.js_text(h, "`String(x)`");
        self.concat_parts(vec![part], span)
    }

    /// `Number(x)`: std's `Number(s)` (function `d`) for a string, the value itself for a number,
    /// `1` / `0` for a boolean, `0` for `null` (`Number()` is `0`), `toNumber()` for a `BigInt`, and
    /// `+x` of it as an `any` for anything else.
    pub(super) fn number_call(&mut self, d: DefId, args: &[ast::Expr], span: Span) -> hir::Expr {
        if !self.conversion_arity("Number", args, span) {
            return self.error_expr(span);
        }
        let Some(a) = args.first().filter(|a| !is_null_lit(a)) else {
            return self.mk(H::Lit(hir::Lit::Float(0.0)), self.cx.ty.f64, span);
        };
        let h = self.used_as_is(a, |s| s.expr(a, None, Want::Borrow));
        self.number_of(d, h, span)
    }

    /// `Number(h)` of the checked value `h` ([`Self::number_call`]; `d` is std's `Number`).
    pub(super) fn number_of(&mut self, d: DefId, h: hir::Expr, span: Span) -> hir::Expr {
        let f64 = self.cx.ty.f64;
        let h = self.unbrand(h);
        let t = self.cx.widened(h.ty);
        let ty = &self.cx.ty;
        if t == ty.str_ {
            let h = self.coerce(h, ty.str_);
            // `Number(s[i])` past the end is `NaN`, as of any text that is no number.
            let h = self.missing_text(h);
            let kind = H::Call {
                callee: Callee::Def(d, vec![]),
                args: vec![h],
            };
            return self.mk(kind, f64, span);
        }
        if self.is_bigint(t) {
            let to_number = ast::Ident {
                name: "toNumber".to_string(),
                span,
            };
            return self.method_call_on(h, &to_number, &[], &[], Some(f64), span);
        }
        let ty = &self.cx.ty;
        if t == ty.bool_ {
            let one = self.mk(H::Lit(hir::Lit::Float(1.0)), f64, span);
            let zero = self.mk(H::Lit(hir::Lit::Float(0.0)), f64, span);
            let h = self.coerce(h, self.cx.ty.bool_);
            let kind = H::If {
                cond: Box::new(h),
                then: Box::new(one),
                els: Box::new(zero),
            };
            return self.mk(kind, f64, span);
        }
        if ty.is_numeric(t) || ty.is_storage_float(t) {
            return match self.try_coerce(h, f64) {
                Ok(h) => h,
                Err(h) => self.mk(H::Cast(Box::new(h)), f64, span),
            };
        }
        if t == ty.error {
            return self.error_expr(span);
        }
        // `Number(f())` of an `f()` that never returns: the call is evaluated, and the
        // conversion is never reached (#4476).
        if t == ty.never {
            return self.coerce(h, f64);
        }
        let h = match self.number_by_member(d, h, span) {
            Ok(n) => return n,
            Err(h) => h,
        };
        // Anything else (an `any`, an `unknown`, `undefined`, a type parameter, an object) takes
        // JavaScript's `ToNumber`, as `+x` converts an `any`.
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        let h = self.coerce(h, any);
        self.dynamic_number(h, span)
    }

    /// `Number(h)` of a union with primitives (`i64 | f64`, `string | number`), or of one that may be
    /// missing (`number | undefined`): by the member it holds, so none of them is boxed as an
    /// `any`. In a variable or a field the other members may be objects, which take `ToNumber`
    /// (`typeof c === "number"` leaves a union with two number types as it is). `Err(h)` for any
    /// other value.
    fn number_by_member(
        &mut self,
        d: DefId,
        h: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let sty = h.ty;
        let inner = self.cx.ty.core(sty).unwrap_or(sty);
        let (def, members) = match self.cx.union_def(inner) {
            Some((def, _)) => (Some(def), self.cx.union_members(inner).unwrap_or_default()),
            None if inner != sty => (None, vec![inner]),
            None => return Err(h),
        };
        let primitive = |s: &mut Self, m: TyId| {
            let t = s.cx.widened(m);
            let ty = &s.cx.ty;
            t == ty.str_ || t == ty.bool_ || ty.is_numeric(t) || ty.is_storage_float(t)
        };
        let taken: Vec<bool> = members.iter().map(|m| primitive(self, *m)).collect();
        let all = !members.is_empty() && !taken.contains(&false);
        if !(all || taken.contains(&true) && is_place(&h)) {
            return Err(h);
        }
        let f64 = self.cx.ty.f64;
        let mut arms = vec![];
        for n in (self.cx.ty.nothing_of(sty).into_iter()).flat_map(Nothing::each) {
            let value = match n {
                Nothing::Null => 0.0,
                _ => f64::NAN,
            };
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, sty, span),
                guard: None,
                body: self.mk(H::Lit(hir::Lit::Float(value)), f64, span),
            });
        }
        for (v, m) in members.into_iter().enumerate().filter(|(v, _)| taken[*v]) {
            let (b, mode) = self.option_binding(&h, m, "<number>", false);
            let mut pat = self.pat(P::Binding(b, mode), m, span);
            if let Some(def) = def {
                let variant = P::Variant {
                    def,
                    variant: v as u32,
                    args: vec![pat],
                };
                pat = self.pat(variant, inner, span);
            }
            if inner != sty {
                pat = self.present_pat(pat, sty, span);
            }
            let read = self.mk(H::Local(b, mode), m, span);
            arms.push(hir::Arm {
                pat,
                guard: None,
                body: self.number_of(d, read, span),
            });
        }
        if let Some(any) = self.any_ty().filter(|_| !all) {
            // The value the match is on, not the place again: `xs[next()]` runs `next` once.
            let (b, mode) = self.option_binding(&h, sty, "<number>", false);
            let read = self.mk(H::Local(b, mode), sty, span);
            let other = self.coerce(read, any);
            arms.push(hir::Arm {
                pat: self.pat(P::Binding(b, mode), sty, span),
                guard: None,
                body: self.dynamic_number(other, span),
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, f64, span))
    }

    /// `Boolean(x)`: whether `x` is truthy (`Boolean()` is `false`).
    pub(super) fn boolean_call(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        let b = self.cx.ty.bool_;
        if !self.conversion_arity("Boolean", args, span) {
            return self.error_expr(span);
        }
        let Some(a) = args.first().filter(|a| !is_null_lit(a)) else {
            return self.mk(H::Lit(hir::Lit::Bool(false)), b, span);
        };
        let h = self.used_as_is(a, |s| s.expr(a, None, Want::Borrow));
        self.truthy(h)
    }

    /// `Boolean` named where a function type is expected (`xs.filter(Boolean)`, #5619): the
    /// arrow `(x) => Boolean(x)` of that type. `None` for another name or type.
    pub(super) fn boolean_value(
        &mut self,
        id: &ast::Ident,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        if crate::global_this::global_spelling(&id.name) != "Boolean" {
            return None;
        }
        self.conversion_value(id, exp)
    }

    /// The arrow `(x) => f(x)` for the conversion `f` that `id` names (`Boolean`, `String`:
    /// `xs.map(String)`) where a function type is expected; `None` for another type.
    pub(super) fn conversion_value(
        &mut self,
        id: &ast::Ident,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        let exp = exp?;
        if self.cx.ctor_sig(exp).is_some() {
            return None;
        }
        let f = self.cx.ty.core(exp).unwrap_or(exp);
        if !matches!(self.cx.ty.kind(f), TyKind::FnPtr { params, .. } if !params.is_empty()) {
            return None;
        }
        let body = call_ident(&id.name, vec![ident_expr("#a0", id.span)], id.span);
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![arrow_param("#a0", false, id.span)].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(body)),
            is_async: false,
        };
        let arrow = synth(arrow, id.span);
        self.note_fn_name(&arrow, crate::global_this::global_spelling(&id.name));
        Some(self.expr(&arrow, Some(exp), Want::Move))
    }

    /// `Date.now` (of the class `date`) read in a program: `() => Date.now() as number`, whose
    /// result is a `number` as a call's is there (the method's own is an integer). One value for
    /// the program, so `clock === Date.now` holds for it.
    pub(super) fn clock_value(
        &mut self,
        date: DefId,
        prop: &ast::Ident,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if prop.name != "now" || self.cx.scopes[self.module].is_std {
            return None;
        }
        let f64 = self.cx.ty.f64;
        let f = exp.map(|t| self.cx.ty.core(t).unwrap_or(t));
        if f.is_some_and(
            |f| !matches!(self.cx.ty.kind(f), TyKind::FnPtr { ret, .. } if *ret == f64),
        ) {
            return None;
        }
        let callee = ast::ExprKind::Member {
            object: Box::new(ident_expr("Date", span)),
            prop: prop.clone(),
            optional: false,
        };
        let call = ast::ExprKind::Call {
            callee: Box::new(synth(callee, span)),
            type_args: vec![],
            args: vec![],
            optional: false,
        };
        let number = ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: "number".into(),
                span,
            }],
            args: vec![],
        };
        let body = ast::ExprKind::Cast {
            expr: Box::new(synth(call, span)),
            ty: Box::new(ast::TypeExpr { kind: number, span }),
        };
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(synth(body, span))),
            is_async: false,
        };
        let ty = self.cx.ty.fn_ptr(vec![], f64);
        let arrow = synth(arrow, span);
        self.note_fn_name(&arrow, &prop.name);
        let h = self.ctor_global((date, ty), date, arrow, Some(ty), Want::Move, span)?;
        // As the function type itself: what is expected may be a `T | undefined` that a default
        // fills in, which the value is present in.
        Some(match f {
            Some(f) => self.coerce(h, f),
            None => h,
        })
    }

    /// At most one argument, as TypeScript requires (the others are reported and checked).
    fn conversion_arity(&mut self, name: &str, args: &[ast::Expr], span: Span) -> bool {
        if args.len() <= 1 {
            return true;
        }
        self.arg_count_error(&format!("function `{name}`"), 0, 1, args.len(), span);
        self.check_args_loose(args);
        false
    }
}

fn is_null_lit(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Null) => true,
        ast::ExprKind::Paren(x) => is_null_lit(x),
        _ => false,
    }
}
