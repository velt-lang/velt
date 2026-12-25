//! JS's `BigInt(x)` (#1088): the global `BigInt` is velt/math's class, which JavaScript calls as a
//! function. A bigint is itself; an integer literal up to 2^53 is `new BigInt(k)`; a number, a
//! string and a boolean go through the global's `bigIntOfNumber` / `bigIntOfString` /
//! `bigIntOfBoolean` (std/prelude/bigint/convert.velt), which throw JS's `RangeError` and
//! `SyntaxError`. Any other argument is TypeScript's TS2345.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, DefId, ExprKind as H, TyId};

impl FnCx<'_, '_> {
    /// `l == r` / `l != r` (strict or not) of two bigints: by value, `l.compareTo(r) == 0`, where
    /// a class compares by identity. `Err` gives the operands back for any other comparison.
    pub(crate) fn bigint_eq(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        use ast::BinaryOp as B;
        let (lt, rt) = (self.cx.widened(l.ty), self.cx.widened(r.ty));
        let eq = match op {
            B::Eq | B::StrictEq => hir::BinOp::Eq,
            B::NotEq | B::StrictNotEq => hir::BinOp::NotEq,
            B::Lt | B::LtEq | B::Gt | B::GtEq => {
                return self.bigint_number_order(op, (l, lt), (r, rt), span);
            }
            _ => return Err(Box::new((l, r))),
        };
        let both = self.is_bigint(lt) && self.is_bigint(rt);
        let found = both
            .then(|| self.param_ordering(hir::BinOp::Lt, l.ty, r.ty))
            .flatten();
        match found {
            Some(slot) => Ok(self.compare_via(slot, eq, l, r, span)),
            None => Err(Box::new((l, r))),
        }
    }

    /// Is class `d` velt/math's `BigInt`?
    pub(super) fn is_bigint_class(&self, d: DefId) -> bool {
        self.cx
            .adt(d)
            .is_some_and(|a| a.qual_name == velt_common::std_item!(math_bigint, "BigInt"))
    }

    /// `l < r` (`<=`, `>`, `>=`) of a bigint and a number, either side: by their values, as in
    /// JavaScript (`10n < 10.5`), through the global's `bigIntCompareNumber`, which gives `NaN`
    /// for a `NaN`, so every ordering is false.
    fn bigint_number_order(
        &mut self,
        op: ast::BinaryOp,
        (l, lt): (hir::Expr, TyId),
        (r, rt): (hir::Expr, TyId),
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        use ast::BinaryOp as B;
        let left = self.is_bigint(lt) && self.is_number_ty(rt);
        if !left && !(self.is_bigint(rt) && self.is_number_ty(lt)) {
            return Err(Box::new((l, r)));
        }
        use velt_common::std_hooks::{hook_index, HOOKS};
        let Some(d) = self
            .cx
            .hook_fn(&HOOKS[hook_index::big_int_compare_number], span)
        else {
            // std without the row: the ICE is reported, not a type mismatch after it.
            if self.cx.loads.is_some() {
                return Ok(self.error_expr(span));
            }
            return Err(Box::new((l, r)));
        };
        let f64 = self.cx.ty.f64;
        let (big, num) = if left { (l, r) } else { (r, l) };
        let num = self.coerce(num, f64);
        let call = self.mk(
            H::Call {
                callee: hir::Callee::Def(d, vec![]),
                args: vec![big, num],
            },
            f64,
            span,
        );
        // `k < b` is `b > k`.
        let op = match (op, left) {
            (B::Lt, true) | (B::Gt, false) => hir::BinOp::Lt,
            (B::LtEq, true) | (B::GtEq, false) => hir::BinOp::LtEq,
            (B::Gt, true) | (B::Lt, false) => hir::BinOp::Gt,
            _ => hir::BinOp::GtEq,
        };
        let zero = self.mk(H::Lit(hir::Lit::Float(0.0)), f64, span);
        let cmp = H::Binary {
            op,
            lhs: Box::new(call),
            rhs: Box::new(zero),
        };
        Ok(self.mk(cmp, self.cx.ty.bool_, span))
    }

    /// `BigInt(args)`, `id` naming class `d` ([`Self::is_bigint_class`]).
    pub(super) fn bigint_call(
        &mut self,
        id: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let [a] = args else {
            self.arg_count_error("function `BigInt`", 1, 1, args.len(), span);
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        if int_lit(a) {
            let class = ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![id.clone()],
                    args: vec![],
                },
                span: id.span,
            };
            return self.new_expr(&class, args, None, span);
        }
        let h = self.expr(a, None, Want::Move);
        let h = self.unbrand(h);
        let t = self.cx.widened(h.ty);
        if self.is_bigint(t) {
            return h;
        }
        use velt_common::std_hooks::{hook_index as ix, HOOKS};
        let ty = &self.cx.ty;
        let (f, want) = if t == ty.str_ {
            (ix::big_int_of_string, ty.str_)
        } else if t == ty.bool_ {
            (ix::big_int_of_boolean, ty.bool_)
        } else if ty.is_numeric(t) || ty.is_storage_float(t) || t == ty.never {
            // `BigInt(f())` of an `f()` that never returns takes the number path: the call is
            // evaluated, and the conversion is never reached (#4476).
            (ix::big_int_of_number, ty.f64)
        } else {
            if t != self.cx.ty.error {
                let shown = self.cx.display(h.ty);
                self.cx.error(Diagnostic::error(
                    format!("argument of type `{shown}` is not assignable to parameter of type `string | number | bigint | boolean` (TypeScript's TS2345)"),
                    a.span,
                ));
            }
            return self.error_expr(span);
        };
        let Some(d) = self.cx.hook_fn(&HOOKS[f], span) else {
            return self.error_expr(span);
        };
        let ret = self.cx.fn_info(d).ret;
        self.call_throws(d, &[], ret, span);
        let h = self.coerce(h, want);
        let kind = H::Call {
            callee: hir::Callee::Def(d, vec![]),
            args: vec![h],
        };
        self.mk(kind, ret, span)
    }
}

/// Is `e` an integer literal, maybe negated (`BigInt(10)`, `BigInt(-1)`), that a number holds
/// exactly (at most 2^53)? A larger one is the double it stands for in JavaScript
/// (`BigInt(9007199254740993)` is `9007199254740992n`), converted as a number is.
fn int_lit(e: &ast::Expr) -> bool {
    const EXACT: u128 = 1 << 53;
    match &e.kind {
        ast::ExprKind::Paren(inner) => int_lit(inner),
        ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => *value <= EXACT,
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => {
            matches!(&expr.kind, ast::ExprKind::Lit(ast::Lit::Int { value, .. }) if *value <= EXACT)
        }
        _ => false,
    }
}

/// Is `e` an integer literal of 2 to 36, a radix `toString` always takes?
pub(super) fn radix_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => radix_literal(inner),
        ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => (2..=36).contains(value),
        _ => false,
    }
}
