//! The element type of an array literal without an expected type (`array_lit_in`), joined from
//! its elements as TypeScript joins them: a nullable element's type, a common base class, the
//! errors of promises and of functions returning promises, a function the never-ending ones
//! convert to.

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
    /// into `out`. One that never settles (`Promise<never>`, an `async` function that always
    /// throws) fits any value: `[g(), stopA()]` is `Promise<number, Error>[]`.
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
        let mut errors = vec![];
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                out[i] = Some(self.expr(e, Some(first), Want::Move));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            match self.cx.ty.kind(t).clone() {
                // One that never settles (`Promise<never>`) fits any value.
                TyKind::Promise(v, err) if v == value || v == never => errors.push(err),
                TyKind::Promise(v, err) if value == never => {
                    value = v;
                    errors.push(err);
                }
                // Another value type: the element doesn't convert, which `coerce` reports.
                _ => return first,
            }
        }
        let errors: Vec<TyId> = errors.into_iter().filter(|e| *e != never).collect();
        let err = self.cx.error_union(&errors).unwrap_or(never);
        self.cx.ty.promise_rejecting(value, err)
    }

    /// Is `t` a function type returning a promise (an `async` function's)?
    pub(super) fn promise_fn(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::FnPtr { ret, .. }
            if matches!(self.cx.ty.kind(*ret), TyKind::Promise(..)))
    }

    /// Element type of an array literal whose first element is a function returning a promise
    /// (`[grow, stop]`, `async` functions): a function of the same parameters returning a
    /// promise of the value the elements give (one that never settles, `Promise<never>`, fits
    /// any) and rejecting with the union of their errors, as TS has no error types to tell them
    /// apart (#4382). Checks the elements into `out`; `first` when they differ otherwise, which
    /// `coerce` then reports.
    pub(super) fn common_fn_rejection(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        let TyKind::FnPtr {
            params,
            throws,
            rest,
            ..
        } = self.cx.ty.kind(first).clone()
        else {
            return first;
        };
        let (mut value, mut errors) = (None, vec![]);
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                out[i] = Some(self.expr(e, Some(first), Want::Move));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            let TyKind::FnPtr {
                params: p,
                ret,
                throws: x,
                rest: r,
            } = self.cx.ty.kind(t).clone()
            else {
                return first;
            };
            let TyKind::Promise(v, err) = *self.cx.ty.kind(ret) else {
                return first;
            };
            if p != params || x != throws || r != rest {
                return first;
            }
            match value {
                _ if self.cx.ty.is_bottom(v) => {}
                Some(w) if w != v => return first,
                _ => value = Some(v),
            }
            errors.push(err);
        }
        let never = self.cx.ty.never;
        let errors: Vec<TyId> = errors.into_iter().filter(|e| *e != never).collect();
        let err = self.cx.error_union(&errors).unwrap_or(never);
        let ret = self.cx.ty.promise_rejecting(value.unwrap_or(never), err);
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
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
