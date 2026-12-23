//! "must return a value on every path" (`FnCx::check_returns`): a function whose result is
//! written or inferred and whose end is reachable returns `undefined` there, or is an error.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::{FnCx, Want};
use crate::hir;

impl FnCx<'_, '_> {
    /// "must return a value on every path" for non-void functions. A function whose result may
    /// be `undefined` returns it at the end, as in TypeScript (issue #930). `written`: the
    /// function writes its result type; only then are its paths ended as TypeScript's TS2366
    /// sees them (an inferred result is checked against Velt's own reachability, #4382).
    pub fn check_returns(
        &mut self,
        name: &str,
        ret: hir::TyId,
        span: Span,
        block: &mut hir::Block,
        from_context: bool,
        written: bool,
    ) {
        if self.never_end_reachable(name, ret, span, block) {
            return;
        }
        let ends = if written {
            crate::flow::block_ends_tsc(block, &self.cx.ty, &self.f.locals)
        } else {
            crate::flow::block_diverges(block, &self.cx.ty)
        };
        if ret != self.cx.ty.unit && !self.cx.ty.is_bottom(ret) && !ends {
            if self
                .cx
                .ty
                .nothing_of(ret)
                .is_some_and(|n| n.has_undefined())
            {
                let end = Span::new(block.span.file, block.span.hi, block.span.hi);
                let value = self.mk(hir::ExprKind::Lit(hir::Lit::Null), ret, end);
                block.stmts.push(hir::Stmt {
                    kind: hir::StmtKind::Return(Some(value)),
                    span: end,
                });
                return;
            }
            // A member of the result's union allows it (`R | Promise<R>` at `R = number |
            // undefined`).
            if self.member_allows_undefined(ret) {
                return self.end_with_undefined(ret, block);
            }
            // A function declared to return `any`, or an arrow typed by its context to return
            // `any` or `unknown` (sigx's `WatchCallback` returns `any`), returns `undefined` at
            // its end, as in TypeScript; a function declared `unknown` must return (TS2355).
            let dynamic = match self.cx.dynamic(ret) {
                Some(crate::any::Dynamic::Any) => true,
                Some(crate::any::Dynamic::Unknown) => from_context,
                _ => false,
            };
            if dynamic {
                return self.end_with_undefined(ret, block);
            }
            let rty = self.cx.display(ret);
            let short = name.rsplit("::").next().unwrap_or(name);
            self.cx.error(
                Diagnostic::error(
                    format!("function `{short}` must return a value of type `{rty}` on every path"),
                    span,
                )
                .with_note(format!("expected {rty}, found void")),
            );
        }
    }

    /// Does a member of the union `ret` allow `undefined` itself?
    pub(super) fn member_allows_undefined(&mut self, ret: hir::TyId) -> bool {
        let members = self.cx.union_members(ret).unwrap_or_default();
        (members.iter()).any(|m| self.cx.ty.nothing_of(*m).is_some_and(|n| n.has_undefined()))
    }

    /// `return undefined;` as a `ret` at the end of `block`.
    fn end_with_undefined(&mut self, ret: hir::TyId, block: &mut hir::Block) {
        let end = Span::new(block.span.file, block.span.hi, block.span.hi);
        let value = self.undefined_as(ret, end);
        block.stmts.push(hir::Stmt {
            kind: hir::StmtKind::Return(Some(value)),
            span: end,
        });
    }

    /// `undefined` as a `ret`, which takes it in a member or is dynamic, at `end`.
    pub(super) fn undefined_as(&mut self, ret: hir::TyId, end: Span) -> hir::Expr {
        let undefined = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Lit(ast::Lit::Undefined),
            span: end,
        };
        let value = self.expr(&undefined, Some(ret), Want::Move);
        self.coerce(value, ret)
    }
}
