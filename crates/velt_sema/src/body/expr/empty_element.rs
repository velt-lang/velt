//! An element of an empty array literal (`[][0]`), which TypeScript types `never`: there is
//! none, so JavaScript reads `undefined` whatever the index (#6294). Where a value that may be
//! `undefined` is expected (`const x: any = [][0]`) and as the operand of a test (`[][0] ??
//! "d"`, `[][0] === undefined`, `typeof [][0]`) it is that `undefined`, the index evaluated.
//! Anywhere else (`const n: number = [][0]`) the read stays, and stops as one out of bounds does.

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir::{self, Callee, ExprKind as H, TyId};

impl FnCx<'_, '_> {
    /// `h`, or `undefined` after its index where `h` is an element of `[]`.
    pub(crate) fn empty_element(&mut self, h: hir::Expr) -> hir::Expr {
        match h.kind {
            H::Index { base, index, .. } if is_empty_literal(&base) => {
                let index = self.index_as_written(*index);
                self.void_as_undefined(index)
            }
            _ => h,
        }
    }

    /// The index `i` without the check that it is a whole number: JavaScript reads `undefined`
    /// for any (`[][NaN]`).
    fn index_as_written(&mut self, i: hir::Expr) -> hir::Expr {
        let check = self.cx.prelude_fn(velt_common::std_hook!(float_index));
        match i.kind {
            H::Call {
                callee: Callee::Def(d, _),
                mut args,
            } if Some(d) == check && args.len() == 1 => args.remove(0),
            _ => i,
        }
    }

    /// `s ?? rhs` of an element `lhs` of `[]`, checked as `s` (`undefined` after its index): `rhs`,
    /// itself `undefined` where it is such an element and `exp` takes one (`[][0] ?? [][1]`).
    /// `None` for any other `lhs`.
    pub(super) fn empty_element_nullish(
        &mut self,
        lhs: &ast::Expr,
        s: &hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Index { object, .. } = &strip_parens(lhs).kind else {
            return None;
        };
        let empty = matches!(&strip_parens(object).kind, ast::ExprKind::Array(xs) if xs.is_empty());
        if !empty || s.ty != self.cx.ty.undefined() {
            return None;
        }
        let d = self.expr(rhs, exp, Want::Move);
        let d = match exp.is_none_or(|t| self.takes_nothing(t)) {
            true => self.empty_element(d),
            false => d,
        };
        let ty = d.ty;
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(s.clone()),
                span,
            }],
            value: Some(Box::new(d)),
            span,
        };
        Some(self.mk(H::Block(block), ty, span))
    }

    /// `h` as an `exp` that takes `undefined`, where `h` is an element of `[]`.
    pub(super) fn empty_element_as(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if h.ty != self.cx.ty.never || !self.takes_nothing(exp) {
            return Err(h);
        }
        let h = self.empty_element(h);
        match h.ty == self.cx.ty.never {
            true => Err(h),
            false => Ok(self.coerce(h, exp)),
        }
    }
}

fn is_empty_literal(e: &hir::Expr) -> bool {
    matches!(&e.kind, H::ArrayLit(items) if items.is_empty())
}
