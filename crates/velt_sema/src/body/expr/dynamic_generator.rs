//! What a function held as `any` returns where a function type returning a generator is expected
//! (`x.g = function* () { … }` with `x: any` and `g: () => Generator<number>`, #5444): the
//! generator, whose own error type is another than the wanted one's, passed through a generator of
//! the wanted type (std/lang/hooks/any_generator_view.velt), as one of a known error type is
//! ([`super::generator_widen`]). The wanted type takes whatever a call through `any` throws: one
//! written without an error type is a site ([`crate::ctx::Ctx::seed_dynamic_rejection`]).

use velt_common::std_hooks::{hook_index as ix, HOOKS};

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// In the closure calling a function held as `any` (`dynamic_as_fn`): its result `h`, an
    /// `any`, as the generator type `exp` that throws `any`. `Err(h)` for another conversion,
    /// one to a type that can't throw what the generator may among them (an exact check).
    pub(super) fn dynamic_generator(
        &mut self,
        h: hir::Expr,
        exp: hir::TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Adt(d, args) = self.cx.ty.kind(exp).clone() else {
            return Err(h);
        };
        if !self.dyn_fn.forwarding || !self.cx.is_generator_class(d) {
            return Err(h);
        }
        // Its `next()` is called on the program's behalf (`throws::any_calls::generator_throws`).
        self.cx.method_facts.any_iterated = true;
        let never = self.cx.ty.never;
        let takes_any = args.len() >= 2 && Some(args[1]) == self.cx.any_type();
        if !takes_any || args[2..].iter().any(|n| *n != never) {
            return Err(h);
        }
        let hook = match Some(d) == self.cx.async_generator_class() {
            true => ix::any_async_generator,
            false => ix::any_generator,
        };
        let span = h.span;
        let Some(f) = self.cx.hook_fn(&HOOKS[hook], span) else {
            return Err(h);
        };
        self.cx.fn_views.generators = true;
        let call = H::Call {
            callee: hir::Callee::Def(f, vec![args[0], args[1]]),
            args: vec![self.share_if_place(h)],
        };
        Ok(self.mk(call, exp, span))
    }
}
