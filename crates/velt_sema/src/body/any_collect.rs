//! `Array.from(x)`, `new Map(x)`, `new Set(x)` and `Object.fromEntries(x)` of an `any` `x`: its values
//! are those a spread of it gives (`[...x]`, [`FnCx::any_iterator_values`]), so what a spread takes they
//! take too: an array, a string, a `Map`, a `Set`, an iterator of one or a proxy (#6898).

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;
use velt_syntax::ast;

use super::FnCx;
use crate::any::Dynamic;
use crate::hir::{self, ExprKind as H, Intrinsic, Nothing, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// What `Array.from(h)` makes an array of, as an `any[]`, for an `any` `h`; any other `h` as it is.
    pub(super) fn any_values_array(&mut self, h: hir::Expr) -> hir::Expr {
        if self.cx.dynamic(h.ty) != Some(Dynamic::Any) {
            return h;
        }
        let (list, span) = (self.cx.ty.array(h.ty), h.span);
        let (any, values) = (h.ty, self.any_iterator_values(h));
        // (The module is loaded: the values came from it.)
        let values = match self.cx.hook_fn(&HOOKS[ix::any_array_like], span) {
            Some(_) => hooks::any_array_like(ty::Any::of(values)).emit(self, any, span),
            None => values,
        };
        self.coerce(values, list)
    }

    /// `Object.fromEntries(x)` of an `any` `x`, `values` being its values (`Array.from(x)`): an
    /// `any`, as in TypeScript.
    pub(super) fn any_from_entries(&mut self, values: ast::Expr, span: Span) -> hir::Expr {
        let hook = &HOOKS[ix::any_from_entries];
        match self.cx.hook_fn(hook, span) {
            Some(d) => self.fn_call(d, hook.item, &[], &[values], None, span),
            None => self.error_expr(span),
        }
    }

    fn any_values_as(&mut self, h: hir::Expr, list: TyId) -> hir::Expr {
        let values = self.any_iterator_values(h);
        self.coerce(values, list)
    }

    /// The argument `h` of `new Map(…)` or `new Set(…)`, whose parameter is `param` (`expected`
    /// with the type arguments known): the values of an `any` as an array of the parameter's
    /// elements, each checked to be one; `any` where a type argument isn't known. None for `null`
    /// and `undefined`. Any other `h` as it is.
    pub(super) fn any_collected_arg(
        &mut self,
        h: hir::Expr,
        param: TyId,
        expected: TyId,
    ) -> hir::Expr {
        if self.cx.dynamic(h.ty) != Some(Dynamic::Any) {
            return h;
        }
        let (any, span) = (h.ty, h.span);
        let known = (self.cx.ty.array_elem(expected)).filter(|&t| !self.cx.ty.has_error(t));
        let elem = match (known, self.cx.ty.array_elem(param)) {
            (Some(t), _) => t,
            (None, Some(t)) if matches!(self.cx.ty.kind(t), TyKind::Tuple(_)) => {
                self.cx.ty.intern(TyKind::Tuple(vec![any, any]))
            }
            _ => any,
        };
        let list = self.cx.ty.array(elem);
        let mut stmts = vec![];
        let h = self.hoist_dynamic(h, &mut stmts);
        let null = self.dynamic_nothing(Nothing::Null, any, span);
        let b = self.cx.ty.bool_;
        let none = self.intrinsic(Intrinsic::AnyLooseEq, vec![h.clone(), null], b, span);
        let kind = H::If {
            cond: Box::new(none),
            then: Box::new(self.mk(H::ArrayLit(vec![]), list, span)),
            els: Box::new(self.any_values_as(h, list)),
        };
        let values = self.mk(kind, list, span);
        self.with_temps_value(stmts, values)
    }
}
