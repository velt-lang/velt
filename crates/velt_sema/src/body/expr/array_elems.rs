//! The element type of an array literal without an expected type (`array_lit_in`), joined from
//! its elements as TypeScript joins them: a nullable element's type, a common base class, the
//! errors of promises, a function the never-ending ones convert to.

use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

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
        let t = &self.cx.ty;
        if t.opt_payload(first).is_some() || t.is_bottom(first) || elems.len() < 2 {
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

    /// Element type of an array literal of promises whose first element is `first`: promises
    /// of the same value that reject with different errors are promises rejecting with the
    /// union of them (`[fa(), fb()]` is `Promise<string, A | B>[]`, and `Promise.all` of it
    /// rejects with `A | B`), as TS has no error types to tell them apart. Checks the elements
    /// into `out`.
    pub(super) fn common_rejection(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        let Some(value) = self.cx.ty.promise_payload(first) else {
            return first;
        };
        let mut errors = vec![];
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                out[i] = Some(self.expr(e, Some(first), Want::Move));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            match self.cx.ty.kind(t) {
                TyKind::Promise(v, err) if *v == value => errors.push(*err),
                // Another value type: the element doesn't convert, which `coerce` reports.
                _ => return first,
            }
        }
        let never = self.cx.ty.never;
        let errors: Vec<TyId> = errors.into_iter().filter(|e| *e != never).collect();
        let err = self.cx.error_union(&errors).unwrap_or(never);
        self.cx.ty.promise_rejecting(value, err)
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
