//! Calls of a type parameter bounded by a function: `T extends (...args: any[]) => any`, or an
//! object type with a call signature and members (`T extends { (...args: any[]): any; name2:
//! string }`, #5843).

use crate::body::FnCx;
use crate::callables::CALL_FIELD;
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// What a call of `f` calls: for a type parameter's value what its bound says it is, `f`
    /// itself otherwise. The function `f` is where every call site makes the parameter the bound
    /// (`fn_bound_value`), the one in an object type's call signature, and the value as an `any`
    /// where the bound takes any arguments: the call then converts them to the types the function
    /// has.
    pub(super) fn bound_callee(&mut self, f: hir::Expr) -> hir::Expr {
        let f = match self.fn_bound_value(f) {
            Ok(h) => return h,
            Err(f) => f,
        };
        let TyKind::Param(p) = *self.cx.ty.kind(f.ty) else {
            return f;
        };
        if self.has_bound_call(p) {
            let span = f.span;
            return match self.call_of_callable(f, span) {
                Some(h) => h,
                None => self.error_expr(span),
            };
        }
        let Some(b) = self.cx.constraint_of(p).filter(|&b| self.is_open_fn(b)) else {
            return f;
        };
        let boxed = match self.generic_as_any(f) {
            Ok(h) => h,
            Err(f) => return f,
        };
        match self.takes_and_gives_any(b) {
            true => boxed,
            false => self.coerce(boxed, b),
        }
    }

    /// [`fn_bound_value`](Self::fn_bound_value) where an `exp` is expected: also a value whose bound
    /// takes any arguments, as a function type `exp` that the bound's converts to.
    pub(super) fn fn_bound_as(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let h = match self.fn_bound_value(h) {
            Ok(f) => return Ok(f),
            Err(h) => h,
        };
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let Some(b) = self.cx.constraint_of(p) else {
            return Err(h);
        };
        if !self.is_open_fn(b) || !self.is_open_fn(exp) || !self.cx.satisfies_constraint(b, exp) {
            return Err(h);
        }
        let boxed = self.generic_as_any(h)?;
        self.try_coerce(boxed, exp)
    }

    /// Has type parameter `p` an object type bound with a call signature?
    fn has_bound_call(&self, p: u32) -> bool {
        (self.bounds.get(p as usize).into_iter().flatten()).any(|b| {
            (self.cx.iface(b.iface)).is_some_and(|i| i.fields.iter().any(|f| f.name == CALL_FIELD))
        })
    }

    /// Is `b` a function type, without type parameters?
    fn is_open_fn(&self, b: TyId) -> bool {
        matches!(self.cx.ty.kind(b), TyKind::FnPtr { .. }) && !self.cx.has_type_params(b)
    }

    /// Is `b` `(...args: any[]) => any`?
    fn takes_and_gives_any(&self, b: TyId) -> bool {
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.cx.ty.kind(b)
        else {
            return false;
        };
        let any = |t: TyId| self.cx.dynamic(t) == Some(crate::any::Dynamic::Any);
        *rest && any(*ret) && params.len() == 1 && self.cx.ty.array_elem(params[0]).is_some_and(any)
    }
}
