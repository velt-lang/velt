//! The element type of an array literal without an expected type (`array_lit_in`), joined from
//! its elements as TypeScript joins them: a nullable element's type, a common base class, the
//! errors of promises and of functions returning promises, a function the never-ending ones
//! convert to.

use crate::body::defaults::without_undefined;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    pub(super) fn callback_results_differ(&self, a: TyId, b: TyId) -> bool {
        matches!(
            (self.cx.ty.kind(a), self.cx.ty.kind(b)),
            (TyKind::FnPtr { ret: x, .. }, TyKind::FnPtr { ret: y, .. })
                if x != y && !self.cx.ty.is_bottom(*x) && !self.cx.ty.is_bottom(*y)
        )
    }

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
        // Containers of functions join the same way (`common_fn_container`).
        let promises = self.promise_elems(first) || self.fn_container(first);
        let t = &self.cx.ty;
        if t.opt_payload(first).is_some() || t.is_bottom(first) || promises || elems.len() < 2 {
            return first;
        }
        let beside = !elems.iter().all(super::is_object_literal);
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                let hint = self.later_elem_hint(e, first);
                out[i] = Some(self.mixed_elem(e, hint, beside));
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

    /// The type element `e` of an array literal whose first element is of type `first` is
    /// checked against: for an arrow where `first` is a function type, `first` unknown in what
    /// it throws and rejects with, so `[async () => 1, async () => { throw e; }]` rejects and
    /// `[() => 1, () => { throw e; }]` throws what the second throws
    /// ([`Self::common_fn_rejection`] joins them, #4907); else `first`. Only the error types are
    /// left open: the parameters stay `first`'s, which the join compares.
    fn later_elem_hint(&mut self, e: &ast::Expr, first: TyId) -> TyId {
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.cx.ty.kind(first).clone()
        else {
            return first;
        };
        // A first function whose result never arrives takes its type from a later one instead
        // (`never_fn_elem`), checked against it as written.
        if super::args::as_arrow(e).is_none() || self.never_result_fn(first) {
            return first;
        }
        let error = self.cx.ty.error;
        let ret = match *self.cx.ty.kind(ret) {
            TyKind::Promise(v, _) => self.cx.ty.promise_rejecting(v, error),
            _ => ret,
        };
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: error,
            rest,
        })
    }

    /// Is `t` a function type returning a promise (an `async` function's)?
    pub(super) fn promise_fn(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::FnPtr { ret, .. }
            if matches!(self.cx.ty.kind(*ret), TyKind::Promise(..)))
    }

    /// Is `t` a function type whose result is or may be a promise (`() => T | Promise<T>`)?
    pub(super) fn may_return_promise(&mut self, t: TyId) -> bool {
        match *self.cx.ty.kind(t) {
            TyKind::FnPtr { ret, .. } => self.cx.promise_part(ret).is_some(),
            _ => false,
        }
    }

    /// The element `e` of an array literal of functions `elem` ([`Self::may_return_promise`]): what
    /// the promise of a function value read there rejects with goes where the literal is stored,
    /// as for a variable's initializer ([`FnCx::flow_into`], #6208).
    pub(super) fn fn_element(&mut self, e: &ast::Expr, elem: TyId) -> hir::Expr {
        if !super::method_value::is_path(e) {
            return self.expr_coerce(e, elem, Want::Move);
        }
        let h = match self.adapted_fn_value(e, elem) {
            Some(h) => h,
            None => self.expr(e, Some(elem), Want::Move),
        };
        let to = self.cx.fn_sites.target;
        self.flow_into(&h, to);
        self.coerce(h, elem)
    }

    /// `elem`, the type of the first element of an array literal, where that is a function which may
    /// be called without a parameter (`[add, sub]` with `add = (a: number, b = 10) => …`) and
    /// another element is not: a function given it, as TypeScript finds the common type (#6766).
    pub(super) fn common_fn_params(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        elem: TyId,
    ) -> TyId {
        let TyKind::FnPtr {
            mut params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(elem).clone()
        else {
            return elem;
        };
        if !params
            .iter()
            .any(|t| crate::body::defaults::takes_undefined(self.cx, *t))
        {
            return elem;
        }
        for (i, e) in elems.iter().enumerate() {
            let typed = match &super::method_value::strip_parens(e).kind {
                ast::ExprKind::Ident(_) => true,
                ast::ExprKind::Arrow { params, .. } => params.iter().all(|p| p.ty.is_some()),
                _ => false,
            };
            if out[i].is_none() && typed {
                out[i] = Some(self.expr(e, None, Want::Move));
            }
            let Some(TyKind::FnPtr { params: own, .. }) =
                out[i].as_ref().map(|h| self.cx.ty.kind(h.ty).clone())
            else {
                continue;
            };
            for (t, o) in params.iter_mut().zip(own) {
                if without_undefined(self.cx, *t) == Some(o) {
                    *t = o;
                }
            }
        }
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// Element type of an array literal whose first element is a function returning a promise
    /// (`[grow, stop]`, `async` functions): a function of the same parameters returning a
    /// promise of the value the elements give (one that never settles, `Promise<never>`, fits
    /// any) and rejecting with the union of their errors, as TS has no error types to tell them
    /// apart (#4382). For other functions (`[() => 1, () => { throw e; }]`), one of the same
    /// parameters and result throwing the union of what they throw (#4907). Checks the elements
    /// into `out`; `first` when they differ otherwise, which `coerce` then reports.
    pub(super) fn common_fn_rejection(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        if !self.promise_fn(first) {
            return self.common_fn_throws(elems, out, first);
        }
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
                let hint = self.later_elem_hint(e, first);
                out[i] = Some(self.expr(e, Some(hint), Want::Move));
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

    /// Is this the callback a call like `keep(cb)` gave back? Only
    /// these results have a common void bound. An unrelated array
    /// of functions must not start discarding results.
    fn returns_bound_callback(&self, h: &hir::Expr) -> bool {
        let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, _),
            ..
        } = &h.kind
        else {
            return false;
        };
        let crate::defs::DefInfo::Fn(f) = &self.cx.info[d.0 as usize] else {
            return false;
        };
        let TyKind::Param(k) = *self.cx.ty.kind(f.ret) else {
            return false;
        };
        let Some(Some(bound)) = f.generics.constraints.get(k as usize) else {
            return false;
        };
        matches!(self.cx.ty.kind(*bound), TyKind::FnPtr { ret, rest: false, .. }
            if *ret == self.cx.ty.unit)
    }

    /// [`Self::common_fn_rejection`] of functions not returning a promise: the first one's
    /// type throwing the union of what the elements throw.
    fn common_fn_throws(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
    ) -> TyId {
        let TyKind::FnPtr {
            params,
            ret,
            throws: first_throws,
            rest,
        } = self.cx.ty.kind(first).clone()
        else {
            return first;
        };
        let mut result = ret;
        let mut errors = vec![];
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                let hint = self.later_elem_hint(e, first);
                out[i] = Some(self.expr(e, Some(hint), Want::Move));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            match self.cx.ty.kind(t).clone() {
                TyKind::FnPtr {
                    params: p,
                    ret: v,
                    throws: x,
                    rest: r,
                } if p == params && r == rest => {
                    // A callback that returns a value converts to one
                    // whose result is ignored, never the other way round.
                    if v != result {
                        if v != self.cx.ty.unit && result != self.cx.ty.unit {
                            return first;
                        }
                        result = self.cx.ty.unit;
                    }
                    errors.push(x);
                }
                _ => return first,
            }
        }
        if result != ret && !out.iter().flatten().all(|h| self.returns_bound_callback(h)) {
            return first;
        }
        if result == ret && errors.iter().all(|x| *x == first_throws) {
            return first;
        }
        let never = self.cx.ty.never;
        let errors: Vec<TyId> = errors.into_iter().filter(|e| *e != never).collect();
        let throws = self.cx.error_union(&errors).unwrap_or(never);
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret: result,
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
