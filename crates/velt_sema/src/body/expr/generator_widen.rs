//! A generator used where a generator of a wider error type is expected (#2085, #2084):
//! `Generator<T>` as `Generator<T, E>`, `AsyncGenerator<T, E>` as `AsyncGenerator<T, F>` where
//! `F` allows every error `E` holds, as TypeScript allows (an interface method implemented by
//! object literals whose generators throw different errors). A generator's results are laid out
//! by its error type, so the value can't just be retyped: it is passed through a generator of
//! the wider type that yields what it yields and converts what it throws to `F`
//! (`generatorWiden` / `asyncGeneratorWiden` in the prelude), as a promise is widened at run time
//! (`Intrinsic::PromiseWiden`). Closing or dropping the outer generator drops the inner one,
//! which closes it.
//!
//! A generator that may throw an `any` only because the program's calls through `any` throw
//! (`throws::any_calls`: such a call in it, or a promise held in what it yields, `param_promise.rs`)
//! is also taken where an iterable of the same values that names no error is expected
//! (`AsyncIterable<T>`): never a compile error, as where such an error leaves a function. It
//! is put in an iterator that throws nothing and reports such an error as uncaught
//! (`EndingGenerator` / `EndingAsyncGenerator` in the prelude).

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;

use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `h` (a generator) as generator type `exp` of the same class and values whose error type
    /// allows every error of `h`'s; `Err(h)` for any other conversion.
    pub(super) fn widen_generator(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let span = h.span;
        let Some((f, args)) = self.generator_widener(h.ty, exp, span) else {
            return self.ending_generator(h, exp);
        };
        let call = H::Call {
            callee: hir::Callee::Def(f, args),
            args: vec![h],
        };
        Ok(self.mk(call, exp, span))
    }

    /// `h`, a generator that throws the `any` of calls through `any`, as the iterable type `exp`,
    /// which names no error (module docs); `Err(h)` for any other conversion.
    fn ending_generator(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Adt(d, args) = self.cx.ty.kind(h.ty).clone() else {
            return Err(h);
        };
        let never = self.cx.ty.never;
        let throws = self.cx.is_generator_class(d)
            && args.len() >= 2
            && args[1] != never
            && args[2..].iter().all(|t| *t == never);
        let given = throws
            && matches!(self.cx.ty.kind(exp), TyKind::Dyn(..))
            && (self.cx.generator_result(exp))
                .is_some_and(|(_, to)| to.len() == 2 && to[1] == never && to[0] == args[0]);
        // While bodies are checked a report of an `any` can't tell the program's own from one a call
        // through `any` threw, and has the program checked again (`throws::any_calls`): not of a
        // generator that says it throws nothing else. An error of its own (a `RangeError`) is
        // reported where calls through `any` throw nothing yet, and noted there: with them it is
        // one `any`, refused as well.
        if !given
            || !(self.cx.throws_only_any_calls(&h)
                || self.cx.any_call_report(h.span, args[1], Some(never)))
        {
            return Err(h);
        }
        let hook = match Some(d) == self.cx.async_generator_class() {
            true => ix::async_generator_ending,
            false => ix::generator_ending,
        };
        self.cx.note_any_ending(&h, args[0], exp);
        let span = h.span;
        let Some(f) = self.cx.hook_fn(&HOOKS[hook], span) else {
            return Err(h);
        };
        let targs = vec![args[0], args[1]];
        let made = self.cx.fn_info(f).ret;
        let t = self.cx.subst(made, &targs);
        let call = H::Call {
            callee: hir::Callee::Def(f, targs),
            args: vec![h],
        };
        let ending = self.mk(call, t, span);
        self.try_coerce(ending, exp)
    }

    /// Does a generator of type `from` widen to generator type `to` ([`Self::widen_generator`])?
    pub(super) fn generator_widens(&mut self, from: TyId, to: TyId) -> bool {
        self.generator_widener(from, to, Span::DUMMY).is_some()
    }

    /// The prelude function that widens a generator of type `from` to `to` (its row of the hook
    /// table), and its type arguments (`T`, the error type and the wider one).
    fn generator_widener(
        &mut self,
        from: TyId,
        to: TyId,
        span: Span,
    ) -> Option<(DefId, Vec<TyId>)> {
        let (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone())
        else {
            return None;
        };
        let never = self.cx.ty.never;
        // `[T, E]` or `[T, E, N]`: the same values, no `next(value)`, and a wider error type.
        let no_next = (xs.iter().skip(2))
            .chain(ys.iter().skip(2))
            .all(|t| *t == never);
        let shape = no_next
            && d == e
            && self.cx.is_generator_class(d)
            && xs.len() >= 2
            && xs.len() == ys.len()
            && xs[0] == ys[0]
            && xs[1] != ys[1]
            && ys[1] != never
            && !self.cx.ty.has_error(xs[1])
            && !self.cx.ty.has_error(ys[1]);
        if !shape || self.cx.error_outside(Some(ys[1]), Some(xs[1])).is_some() {
            return None;
        }
        let args = vec![xs[0], xs[1], ys[1]];
        let hook = match Some(d) == self.cx.async_generator_class() {
            true => ix::async_generator_widen,
            false => ix::generator_widen,
        };
        self.cx.hook_fn(&HOOKS[hook], span).map(|f| (f, args))
    }
}
