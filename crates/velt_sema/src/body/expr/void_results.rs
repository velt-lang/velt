//! An arrow whose expression body gives nothing where a handler's result is expected (#4964,
//! #4965): Velt reads `T | void` as `T | undefined` (`resolve_union`), so a handler type that
//! allows an async handler, `() => void | Promise<void>`, is `() => Promise<void> | undefined`,
//! and TypeScript's `onClick={() => count.set(1)}` gives `undefined` there after its body runs,
//! as a block body falling off its end does. A `() => void` value stored there gets the adapter
//! of any function value converted to another function type (`adapt_fn`), an arrow calling it,
//! which is this case. As in TypeScript, only a result made of `void`, `undefined` and
//! `Promise<void>` takes such a body: a `T | undefined` of a value type `T` still doesn't.

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is `t` a handler's result, `Promise<void> | undefined` (written `void | Promise<void>`):
    /// `undefined` around a promise giving nothing, whatever it rejects with? A `void |
    /// undefined` result already takes a `void` body as it is.
    fn undefined_result(&self, t: TyId) -> bool {
        let unit = self.cx.ty.unit;
        matches!(*self.cx.ty.kind(t), TyKind::Option(x, n)
            if n != Nothing::Null
                && matches!(*self.cx.ty.kind(x), TyKind::Promise(v, _) if v == unit))
    }

    /// The expression body `e` of an arrow whose result is `ret`, when `ret` is a handler's
    /// result and `e` gives nothing: `e` run, then `undefined` as `ret`. `None` otherwise (the body is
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
