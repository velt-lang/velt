//! `<`, `<=`, `>` and `>=` where a side is a union of text and numbers.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::ctor_objects::call_ident;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::global_this::GLOBAL_READ;
use crate::hir::{self, TyId, TyKind};

/// What the values of an operand's type are.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Mixed,
}

impl FnCx<'_, '_> {
    /// `a < b` of two `string | number` (a sort key), or of one and text, as TypeScript allows
    /// it: compared as JavaScript does, two strings as text and anything else as numbers. `Err`
    /// gives other operands back: two texts are the caller's, and one `string | number` against
    /// a `number` is an error there too (TS2365), as are values of two type parameters.
    pub(super) fn text_or_number_ordering(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        // A type parameter bounded by one (`max<T extends string | number>(a: T, b: T)`).
        let bound = |s: &Self, t: TyId| match *s.cx.ty.kind(t) {
            TyKind::Param(n) => s.cx.constraint_of(n).unwrap_or(t),
            _ => t,
        };
        let (lt, rt) = (bound(self, l.ty), bound(self, r.ty));
        let kinds = (self.ordered_kind(lt), self.ordered_kind(rt));
        let (Some(lk), Some(rk)) = kinds else {
            return self.value_of_ordering(op, l, r, span);
        };
        let params = lt != l.ty && rt != r.ty;
        if (lk, rk) == (Kind::Text, Kind::Text) || params && l.ty != r.ty {
            return Err(Box::new((l, r)));
        }
        // Literal types aside, so that a `typeof` leaves one type.
        let (str_, f64_) = (self.cx.ty.str_, self.cx.ty.f64);
        let mixed = self.cx.union_of(&[str_, f64_], false, span);
        let plain = |kind: Kind| match kind {
            Kind::Text => str_,
            Kind::Mixed => mixed,
        };
        let (a, b) = (l.clone(), r.clone());
        let l = self
            .try_coerce(l, lt)
            .and_then(|l| self.try_coerce(l, plain(lk)));
        let r = self
            .try_coerce(r, rt)
            .and_then(|r| self.try_coerce(r, plain(rk)));
        let (Ok(l), Ok(r)) = (l, r) else {
            return Err(Box::new((a, b)));
        };
        let (l, r) = (self.share_if_place(l), self.share_if_place(r));
        let binary = |op: ast::BinaryOp, a: ast::Expr, b: ast::Expr| {
            let kind = E::Binary {
                op,
                lhs: Box::new(a),
                rhs: Box::new(b),
            };
            synth(kind, span)
        };
        let is = |v: &ast::Expr, tag: &str| {
            let expr = Box::new(v.clone());
            let op = ast::UnaryOp::TypeOf;
            let kind = synth(E::Unary { op, expr }, span);
            let tag = synth(E::Lit(ast::Lit::Str(tag.into())), span);
            binary(ast::BinaryOp::StrictEq, kind, tag)
        };
        // `typeof v === "number" ? v : Number(v)`: a number is itself. The global `Number`,
        // whatever the program names so.
        let to_number = format!("{GLOBAL_READ}Number");
        let number = |v: &ast::Expr, kind: Kind| {
            let read = call_ident(&to_number, vec![v.clone()], span);
            let cond = E::Cond {
                cond: Box::new(is(v, "number")),
                then: Box::new(v.clone()),
                els: Box::new(read.clone()),
            };
            match kind {
                Kind::Text => read,
                Kind::Mixed => synth(cond, span),
            }
        };
        Ok(self.with_temp("<left>", l, span, span, |s, a| {
            s.with_temp("<right>", r, span, span, |s, b| {
                let both = binary(ast::BinaryOp::And, is(a, "string"), is(b, "string"));
                let cond = E::Cond {
                    cond: Box::new(both),
                    then: Box::new(binary(op, a.clone(), b.clone())),
                    els: Box::new(binary(op, number(a, lk), number(b, rk))),
                };
                s.expr(&synth(cond, span), None, Want::Move)
            })
        }))
    }

    /// Is `t` text (a string, string literals) or a union of text and numbers?
    fn ordered_kind(&mut self, t: TyId) -> Option<Kind> {
        use hir::LitValue as V;
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        let (str_, f64_) = (self.cx.ty.str_, self.cx.ty.f64);
        let text = |m: TyId| m == str_ || matches!(self.cx.lit_value(m), Some(V::Str(_)));
        let number =
            |m: TyId| m == f64_ || matches!(self.cx.lit_value(m), Some(V::Int(..) | V::Float(..)));
        let known = members.iter().all(|&m| text(m) || number(m));
        let some_text = members.iter().any(|&m| text(m));
        let some_number = members.iter().any(|&m| number(m));
        (known && some_text).then_some(match some_number {
            true => Kind::Mixed,
            false => Kind::Text,
        })
    }
}
