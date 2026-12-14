//! An arrow whose expression body gives nothing where its result type is `T | undefined`
//! (#4964, #4965): Velt reads `T | void` as `T | undefined` (`resolve_union`), so a handler
//! type `() => void | Promise<void>` is `() => Promise<void> | undefined`, and TypeScript's
//! `onClick={() => count.set(1)}` gives `undefined` after its body runs, as a block body falling
//! off its end does. A `() => void` value stored there gets the adapter of any function value
//! converted to another function type (`adapt_fn`), an arrow calling it, which is this case.

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Does `t` allow `undefined` around something other than `void` (`Promise<void> |
    /// undefined`)? A `void | undefined` result already takes a `void` body as it is.
    fn undefined_result(&self, t: TyId) -> bool {
        matches!(*self.cx.ty.kind(t), TyKind::Option(x, n)
            if x != self.cx.ty.unit && n != Nothing::Null)
    }

    /// The expression body `e` of an arrow whose result is `ret`, when `ret` allows `undefined`
    /// and `e` gives nothing: `e` run, then `undefined` as `ret`. `None` otherwise (the body is
    /// returned as written).
    pub(super) fn void_body_as_undefined(&mut self, e: &ast::Expr, ret: TyId) -> Option<hir::Expr> {
        if !self.undefined_result(ret) || self.trial_type(e) != Some(self.cx.ty.unit) {
            return None;
        }
        let h = self.expr(e, None, super::Want::Move);
        let h = self.void_as_undefined(h);
        Some(self.coerce(h, ret))
    }
}
