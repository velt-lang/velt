//! `<`, `<=`, `>` and `>=` of two values of a union of text and numbers.

use velt_common::Span;
use velt_syntax::ast;

use super::ops::hir_binop;
use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `a < b` of two `string | number` (a sort key), as TypeScript allows it: compared as
    /// JavaScript does, two strings as text and anything else as numbers. `Err` gives other
    /// operands back; one `string | number` against a `number` is an error there too (TS2365).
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
        if self.cx.union_def(lt).is_none() || self.cx.union_def(rt).is_none() {
            return Err(Box::new((l, r)));
        }
        let mut both = |t: TyId| {
            use hir::LitValue as V;
            let members = self.cx.union_members(t).unwrap_or_default();
            let (str_, f64_) = (self.cx.ty.str_, self.cx.ty.f64);
            let text = |m: TyId| m == str_ || matches!(self.cx.lit_value(m), Some(V::Str(_)));
            let number = |m: TyId| {
                m == f64_ || matches!(self.cx.lit_value(m), Some(V::Int(..) | V::Float(..)))
            };
            members.iter().any(|&m| text(m)) && members.iter().all(|&m| text(m) || number(m))
        };
        let any = match both(lt) && both(rt) {
            true => self.any_ty(),
            false => None,
        };
        let (Some(any), Some(op)) = (any, hir_binop(op)) else {
            return Err(Box::new((l, r)));
        };
        let (l, r) = (self.coerce(l, any), self.coerce(r, any));
        Ok(self.dynamic_relational(op, l, r, span))
    }
}
