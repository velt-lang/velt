//! The element type of an array literal of promises (`[fa(), fb()]`, the argument of
//! `Promise.all` and `Promise.allSettled`).

use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Element type of an array literal of promises whose first element is `first`: promises
    /// of the same value that reject with different errors are promises rejecting with the
    /// union of them (`[fa(), fb()]` is `Promise<string, A | B>[]`, and `Promise.all` of it
    /// rejects with `A | B`), as TS has no error types to tell them apart. A `Promise<never>`
    /// (`Promise.reject(e)`) never resolves, so it fits any value: the other elements say what
    /// the value is (`[Promise.reject(e), Promise.resolve(1)]` is `Promise<number, Error>[]`,
    /// #4362). Checks the elements into `out`.
    pub(super) fn common_rejection(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        let Some(mut value) = self.cx.ty.promise_payload(first) else {
            return first;
        };
        let never = self.cx.ty.never;
        // A first `Promise<never>` says nothing about the other elements' value.
        let hint = (value != never).then_some(first);
        let mut errors = vec![];
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                out[i] = Some(self.expr(e, hint, Want::Move));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            match self.cx.ty.kind(t) {
                TyKind::Promise(v, err) if *v == value || *v == never => errors.push(*err),
                TyKind::Promise(v, err) if value == never => {
                    value = *v;
                    errors.push(*err);
                }
                // Another value type: the element doesn't convert, which `coerce` reports.
                _ => return first,
            }
        }
        let errors: Vec<TyId> = errors.into_iter().filter(|e| *e != never).collect();
        let err = self.cx.error_union(&errors).unwrap_or(never);
        self.cx.ty.promise_rejecting(value, err)
    }
}
