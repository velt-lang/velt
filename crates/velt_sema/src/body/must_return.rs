//! "must return a value on every path" (`FnCx::check_returns`): a function whose result is
//! written or inferred and whose end is reachable returns `undefined` there, or is an error.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::{FnCx, Want};
use crate::hir::{self, TyId};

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
            let end = Span::new(block.span.file, block.span.hi, block.span.hi);
            if let Some(value) = self.bare_return_value(ret, end) {
                return end_with(value, block);
            }
            // A function declared to return `any`, or an arrow typed by its context to return
            // `any` or `unknown` (sigx's `WatchCallback` returns `any`), returns `undefined` at
            // its end, as in TypeScript; a function declared `unknown` must have a `return`
            // (TS2355), then its end gives `undefined` too.
            let dynamic = match self.cx.dynamic(ret) {
                Some(crate::any::Dynamic::Any) => true,
                Some(crate::any::Dynamic::Unknown) => from_context || self.f.has_return,
                _ => false,
            };
            if dynamic {
                let value = self.undefined_as(ret, end);
                return end_with(value, block);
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

    /// What `return;` (at `at`), or falling off the end, gives in a function whose result `ret` may
    /// be `undefined` (issue #930): itself, or in a member of the union (`R | Promise<R>` at `R =
    /// number | undefined`; at `R = void`, its `void`). `None` for another result.
    pub(super) fn bare_return_value(&mut self, ret: hir::TyId, at: Span) -> Option<hir::Expr> {
        let allows = |cx: &crate::ctx::Ctx, t: hir::TyId| {
            cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined())
        };
        if allows(self.cx, ret) {
            return Some(self.mk(hir::ExprKind::Lit(hir::Lit::Null), ret, at));
        }
        let members = self.cx.union_members(ret).unwrap_or_default();
        (members.iter())
            .any(|m| *m == self.cx.ty.unit || allows(self.cx, *m))
            .then(|| self.undefined_as(ret, at))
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

/// `return value;` at the end of `block`.
fn end_with(value: hir::Expr, block: &mut hir::Block) {
    block.stmts.push(hir::Stmt {
        span: value.span,
        kind: hir::StmtKind::Return(Some(value)),
    });
}

impl FnCx<'_, '_> {
    /// A function declared to return `never` must not reach its end, as in TypeScript
    /// (TS2534): its callers take it as never returning, so a reachable end would return where
    /// nothing follows. Reports it; whether it did.
    pub(super) fn never_end_reachable(
        &mut self,
        name: &str,
        ret: TyId,
        span: Span,
        block: &hir::Block,
    ) -> bool {
        // An `async` one too (`Promise<never>`, `ret` its value type): awaited, it is taken as
        // never settling, so code after the `await` is unreachable (#4357). As in TypeScript, an
        // `await` of another never-settling promise doesn't end the body (#4382).
        let reachable = ret == self.cx.ty.never
            && self.f.yield_ty.is_none()
            && !crate::flow::block_ends_tsc(block, &self.cx.ty, &self.f.locals);
        if reachable {
            let short = name.rsplit("::").next().unwrap_or(name);
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "function `{short}` returns `never`, so it cannot have a reachable end point"
                    ),
                    span,
                )
                .with_note("throw, loop forever or call a `never` function on every path"),
            );
        }
        reachable
    }
}
