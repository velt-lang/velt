//! A variable without a type annotation that holds the result of a call giving nothing
//! (`const r = log("x")`, `const r = await note("x")`): as in TypeScript, it holds `undefined`
//! (#4400). The variable's type is `undefined`, and its initializer runs, then gives
//! `undefined`. A variable written `: void` stays an error (#1428), and so does one holding the
//! result of an array method that changes the array in place (`const sorted = xs.sort()`),
//! which returns the array in TypeScript and nothing in Velt (`stmt.rs`'s `in_place_note`).

use velt_syntax::ast;

use super::{FnCx, Want};
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// `r = log("y")` for a `let r` holding a `void` result (`void_lets`): the value run, then
    /// `undefined`. Any other store as it is.
    pub(crate) fn void_store(&mut self, place: &hir::Expr, v: hir::Expr) -> hir::Expr {
        match place.kind {
            hir::ExprKind::Local(l, _)
                if v.ty == self.cx.ty.unit && self.f.void_lets.contains(&l) =>
            {
                self.void_as_undefined(v)
            }
            _ => v,
        }
    }

    /// `h`, which gives nothing, run for its effects, then `undefined` (of type `undefined`).
    pub(crate) fn void_as_undefined(&mut self, h: hir::Expr) -> hir::Expr {
        let span = h.span;
        let ty: TyId = self.cx.ty.undefined();
        let lit = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Lit(ast::Lit::Undefined),
            span,
        };
        let value = self.expr(&lit, Some(ty), Want::Move);
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Expr(h),
            span,
        };
        let block = hir::Block {
            stmts: vec![stmt],
            value: Some(Box::new(value)),
            span,
        };
        self.mk(hir::ExprKind::Block(block), ty, span)
    }
}
