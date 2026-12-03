//! The element type of an array literal of promises (`[fa(), fb()]`, the argument of
//! `Promise.all` and `Promise.allSettled`), plain or with spreads (`spread_array`).
//!
//! One rule joins the elements' types ([`FnCx::join_promises`]): promises of one value type
//! that reject with different errors are promises rejecting with the union of them (`[fa(),
//! fb()]` is `Promise<string, A | B>[]`, and `Promise.all` of it rejects with `A | B`), as TS
//! has no error types to tell them apart; and a `Promise<never>` (`Promise.reject(e)`) never
//! resolves, so it fits any value type: the other elements say what the value is
//! (`[Promise.reject(e), Promise.resolve(1)]` is `Promise<number, Error>[]`, #4362). Arrays of
//! such promises join by their elements (`[[Promise.reject(e)], [Promise.resolve(1)]]` is a
//! `Promise<number, Error>[][]`), and `null` and `undefined` stay allowed.

use velt_syntax::ast;

use crate::body::narrow::nothing_word;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Element type of an array literal of promises (or arrays of them, [`Self::promise_elems`])
    /// whose first element is of type `first`: the elements' types joined, or `first` when one
    /// doesn't join (`coerce` reports it). Checks the elements into `out`; a `null` or
    /// `undefined` element is left to the caller (`first` allows it).
    pub(super) fn common_rejection(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        // A first `Promise<never>` says nothing about the other elements' value.
        let hint = (!self.never_valued(first)).then_some(first);
        let mut elem = first;
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                if nothing_word(e).is_some() {
                    continue;
                }
                out[i] = Some(self.expr(e, hint, Want::Move));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            match self.join_promises(elem, t) {
                Some(j) => elem = j,
                None => return first,
            }
        }
        elem
    }

    /// The one type of promises (or arrays of them) of types `a` and `b` (module docs): the same
    /// value type, or `never` on one side; errors joined. `None` when they don't join.
    pub(super) fn join_promises(&mut self, a: TyId, b: TyId) -> Option<TyId> {
        if a == b {
            return Some(a);
        }
        let (na, nb) = (self.cx.ty.nothing_of(a), self.cx.ty.nothing_of(b));
        if na.is_some() || nb.is_some() {
            let ca = self.cx.ty.core(a).unwrap_or(a);
            let cb = self.cx.ty.core(b).unwrap_or(b);
            let j = self.join_promises(ca, cb)?;
            let n = match (na, nb) {
                (Some(x), Some(y)) => x.join(y),
                (Some(x), None) | (None, Some(x)) => x,
                (None, None) => return Some(j),
            };
            return Some(self.cx.ty.option_of(j, n));
        }
        let never = self.cx.ty.never;
        match (self.cx.ty.kind(a).clone(), self.cx.ty.kind(b).clone()) {
            (TyKind::Promise(va, ea), TyKind::Promise(vb, eb)) => {
                let value = if va == vb || vb == never {
                    va
                } else if va == never {
                    vb
                } else {
                    return None;
                };
                let errors: Vec<TyId> = [ea, eb].into_iter().filter(|e| *e != never).collect();
                let err = self.cx.error_union(&errors).unwrap_or(never);
                Some(self.cx.ty.promise_rejecting(value, err))
            }
            (TyKind::Array(x), TyKind::Array(y)) => {
                let j = self.join_promises(x, y)?;
                Some(self.cx.ty.array(j))
            }
            _ => None,
        }
    }

    /// Is `t` a promise, or an array of them (`null` and `undefined` allowed)?
    pub(super) fn promise_elems(&self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        match self.cx.ty.kind(t) {
            TyKind::Promise(..) => true,
            TyKind::Array(x) => self.promise_elems(*x),
            _ => false,
        }
    }

    /// Is `t` a `Promise<never>`, or an array of them? It tells nothing about the value type of
    /// the elements next to it.
    pub(super) fn never_valued(&self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        match self.cx.ty.kind(t) {
            TyKind::Promise(v, _) => *v == self.cx.ty.never,
            TyKind::Array(x) => self.never_valued(*x),
            _ => false,
        }
    }
}
