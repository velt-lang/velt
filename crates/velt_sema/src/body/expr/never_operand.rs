//! An operand of type `never` (`boom()[0]`, `"a" in boom()`, `await boom()`, `[...boom()]`):
//! TypeScript accepts it in any position, as `never` converts to every type, and JavaScript
//! evaluates the operands before it, then it, which never gives a value. Where a construct has
//! nothing to build for such an operand, the expression is those operands and then it, of type
//! `never`, instead of an error expression that would drop the call (#4476); lowering stops at
//! it (`velt_vir`'s `never_operand.rs`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, StmtKind as S};

impl FnCx<'_, '_> {
    /// The expression for a construct whose operand `h` is of a bottom type: `before` (the
    /// operands evaluated ahead of it, in order) and then `h` when it is `never`; an error
    /// expression when it is an error, which was reported where it was made.
    pub(crate) fn bottom_operand(
        &mut self,
        before: Vec<hir::Expr>,
        h: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let stmts = (before.into_iter())
            .map(|b| hir::Stmt {
                span: b.span,
                kind: S::Expr(b),
            })
            .collect();
        self.bottom_after(stmts, h, span)
    }

    /// `x++` of a place of a bottom type (a `never` parameter): its read is where it stops.
    pub(crate) fn bottom_place(&mut self, place: &hir::Expr, span: Span) -> hir::Expr {
        let read = self.place_read(place, Want::Borrow);
        self.bottom_operand(vec![], read, span)
    }

    /// As `bottom_operand`, with what comes before `h` already statements (temporaries the
    /// construct bound for its receiver, key or current value, `o[k] += boom()`).
    pub(crate) fn bottom_after(
        &mut self,
        stmts: Vec<hir::Stmt>,
        h: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let never = self.cx.ty.never;
        if h.ty != never {
            return self.error_expr(span);
        }
        if stmts.is_empty() {
            return h;
        }
        let b = super::accessor_rmw::block(stmts, Some(h), span);
        self.mk(H::Block(b), never, span)
    }

    /// The arguments of a builtin that has rules of its own for them
    /// (`Object.defineProperty(boom(), "x", d)`) when one is of type `never`: the arguments
    /// before it, then it; the ones after it are checked, and never run. `None` when none is.
    pub(crate) fn never_arg(&mut self, args: &[&ast::Expr], span: Span) -> Option<hir::Expr> {
        let never = self.cx.ty.never;
        // A literal, an object, an array or a function is a value: only the others are tried.
        let value = |a: &ast::Expr| {
            use ast::ExprKind as A;
            matches!(
                a.kind,
                A::Lit(_)
                    | A::Template { .. }
                    | A::Object(_)
                    | A::Array(_)
                    | A::Arrow { .. }
                    | A::Function(_)
            )
        };
        let at = (args.iter()).position(|a| !value(a) && self.trial_type(a) == Some(never))?;
        let before = (args[..at].iter())
            .map(|a| self.expr(a, None, Want::Move))
            .collect();
        let h = self.expr(args[at], None, Want::Borrow);
        for a in &args[at + 1..] {
            self.expr(a, None, Want::Borrow);
        }
        Some(self.bottom_operand(before, h, span))
    }

    /// An array literal whose spreads give no element type, the first of them (`elems[at]`)
    /// one of a value that never comes (`h`, `[f(), ...boom()]`): the elements before it, then
    /// it. A spread before it was reported; the elements after it are checked, and never run.
    pub(super) fn spread_never(
        &mut self,
        elems: &[ast::Expr],
        at: usize,
        h: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let plain = |e: &ast::Expr| !matches!(e.kind, ast::ExprKind::Spread(_));
        let before = (elems[..at].iter().filter(|e| plain(e)))
            .map(|e| self.expr(e, None, Want::Move))
            .collect();
        for e in elems[at + 1..].iter().filter(|e| plain(e)) {
            self.expr(e, None, Want::Move);
        }
        self.bottom_operand(before, h, span)
    }
}
