//! `+a`, `-a` and `a < b` of class instances: JavaScript asks each for its primitive with the
//! hint `"number"`, the `valueOf()` of its class first. A class whose `valueOf()` returns a number,
//! a string or a boolean is asked directly; one with a `[Symbol.toPrimitive]` as an `any` is.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// Has the class of a `t` a `[Symbol.toPrimitive]` of its own (no `Date`)?
    fn has_to_primitive(&mut self, t: TyId) -> bool {
        let Some((c, _)) = self.adt_of(t) else {
            return false;
        };
        let date = self.cx.prelude_adt("Date");
        if self.cx.class_of(t).is_none() || date.is_some_and(|d| self.cx.class_extends(c, d)) {
            return false;
        }
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        self.callable_method(c, &params, "[Symbol.toPrimitive]")
            .is_some_and(|(_, arity)| arity <= 1)
    }

    fn is_date(&self, t: TyId) -> bool {
        self.adt_of(t)
            .is_some_and(|(d, _)| self.cx.prelude_adt("Date") == Some(d))
    }

    /// The operand `h` of a unary `+` or `-`: its primitive where it is a class instance that has
    /// one (an `any` for a `[Symbol.toPrimitive]`), else `h`.
    pub(super) fn primitive_operand(&mut self, h: hir::Expr) -> hir::Expr {
        if self.concat_value_of_class(h.ty) {
            let span = h.span;
            return self
                .method_call_hir(h.clone(), "valueOf", span)
                .unwrap_or(h);
        }
        self.primitive_as_any(h)
    }

    /// `h`, as an `any` where its class has a `[Symbol.toPrimitive]`.
    fn primitive_as_any(&mut self, h: hir::Expr) -> hir::Expr {
        match self.any_ty().filter(|_| self.has_to_primitive(h.ty)) {
            Some(any) => {
                self.note_dyn_members();
                self.coerce(h, any)
            }
            None => h,
        }
    }

    /// `l op r` (`op` one of `<`, `>`, `<=`, `>=`) where a class instance has a primitive that is
    /// compared. `Err` gives the operands back.
    pub(super) fn value_of_ordering(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        // (Two `Date`s are compared by std's own rule.)
        let dates = [l.ty, r.ty].map(|t| self.is_date(t));
        let date = dates[0] != dates[1];
        let classes =
            [0, 1].map(|i| (date && dates[i]) || self.concat_value_of_class([l.ty, r.ty][i]));
        let asked = [l.ty, r.ty].map(|t| self.has_to_primitive(t));
        let primitive = [l.ty, r.ty].map(|t| self.primitive_ty(t));
        let known = (0..2).all(|i| classes[i] || asked[i] || primitive[i]);
        if !known || !(0..2).any(|i| classes[i] || asked[i]) {
            return Err(Box::new((l, r)));
        }
        // Both operands are evaluated before either is asked: directly only where asking the
        // left one first can't be told.
        let direct = !asked[0] && !asked[1] && !crate::effects::may_change_memory(&r);
        if direct {
            let [a, b] = [&l, &r].map(|h| match self.is_date(h.ty) {
                true => (self.method_call_hir(h.clone(), "valueOf", h.span)).unwrap_or(h.clone()),
                false => self.primitive_operand(h.clone()),
            });
            let (at, bt) = (self.cx.widened(a.ty), self.cx.widened(b.ty));
            if at == bt && (self.cx.ty.is_numeric(at) || at == self.cx.ty.str_) {
                return Ok(self.binary_checked(op, a, b, span));
            }
        }
        let (Some(any), Some(bop)) = (self.any_ty(), super::ops::hir_binop(op)) else {
            return Err(Box::new((l, r)));
        };
        self.note_dyn_members();
        let (l, r) = (self.coerce(l, any), self.coerce(r, any));
        Ok(self.dynamic_relational(bop, l, r, span))
    }
}
