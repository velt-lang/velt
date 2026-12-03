//! The element type of an array literal without an expected type (`array_lit_in`), joined from
//! its elements as TypeScript joins them: a nullable element's type, a common base class, the
//! errors of promises, a function the never-ending ones convert to.

use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// Element type of an array literal whose first element is of the non-nullable type
    /// `first`: the nullable type of the first element that is a `first | null` (or `first |
    /// undefined`), else `first`. Checks the elements into `out`.
    pub(super) fn nullable_elem(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        // Promises, and containers of them, join their elements' errors and nullability place
        // by place (`common_rejection`); checked against the first one's type here, a later
        // `[ok, Promise.reject(e)]` row would no longer be a tuple.
        let promises = self.promise_elems(first);
        let t = &self.cx.ty;
        if t.opt_payload(first).is_some() || t.is_bottom(first) || promises || elems.len() < 2 {
            return first;
        }
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                out[i] = Some(self.mixed_elem(e, first));
            }
            let ty = out[i].as_ref().map_or(first, |h| h.ty);
            if ty != first && self.cx.ty.core(ty) == Some(first) {
                return ty;
            }
        }
        first
    }

    /// Element type of an array literal whose first element is of class `first`: the class of
    /// the elements that every other element's class extends (`[new B(), new A()]` is `A[]`,
    /// as TS infers the common base). Checks the elements into `out`.
    pub(super) fn common_base(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        let mut elem = first;
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                out[i] = Some(self.expr(e, Some(elem), Want::Move));
            }
            let t = out[i].as_ref().map_or(elem, |h| h.ty);
            if t != elem {
                if let Some((base, _)) = self.cx.class_of(t) {
                    if self.cx.is_instance_of(elem, base) {
                        elem = t;
                    }
                }
            }
        }
        self.iterator_elems(out).unwrap_or(elem)
    }

    /// Element type of an array literal whose first element is a function whose result never
    /// arrives (`[stop, note]`): the type of an element it converts to (`(s: string) =>
    /// Promise<void>`). Checks the elements into `out`.
    pub(super) fn never_fn_elem(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        let mut elem = first;
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                out[i] = Some(self.expr(e, Some(elem), Want::Move));
            }
            let t = out[i].as_ref().map_or(elem, |h| h.ty);
            if t != elem && self.never_fn_converts(elem, t) {
                elem = t;
            }
        }
        elem
    }
}
