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
//!
//! Any other iterable or iterator where one of the same values that may throw more is expected
//! (`number[]` or `Iterable<number>` as `Iterable<number, Error>`, #6614) is put in an object that
//! passes its results on (`WidenedIterable` and the like in the prelude): `===` tells the two
//! apart, as it does a widened promise.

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
            // As an iterable of wider errors: as a generator of those first.
            let to = match (self.cx.ty.kind(h.ty).clone(), self.cx.ty.kind(exp)) {
                (TyKind::Adt(d, _), TyKind::Dyn(i, to))
                    if self.cx.is_generator_class(d) && self.cx.is_iteration(*i) =>
                {
                    to.get(1).copied()
                }
                _ => None,
            };
            if let Some(e) = to {
                let wide = self.cx.with_generator_error(h.ty, e);
                if self.generator_widener(h.ty, wide, span).is_some() {
                    let h = self.widen_generator(h, wide)?;
                    return self.try_coerce(h, exp);
                }
            }
            let h = self
                .ending_generator(h, exp)
                .or_else(|h| self.widen_iterable(h, exp));
            return h;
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

    /// `h`, a value that implements the iteration interface of type `exp` with an error type `exp`'s
    /// allows, as one (module docs); `Err(h)` for any other conversion.
    fn widen_iterable(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Dyn(i, to) = self.cx.ty.kind(exp).clone() else {
            return Err(h);
        };
        let never = self.cx.ty.never;
        if !self.cx.is_iteration(i) || to.len() != 2 || to[1] == never {
            return Err(h);
        }
        let named = |cx: &crate::ctx::Ctx, n: &str| cx.prelude_iface(n);
        // The interface the value is taken as, and what makes another of it.
        let (via, hook) = match Some(i) {
            d if d == named(self.cx, "Iterable") => (d, ix::iterable_widen),
            d if d == named(self.cx, "AsyncIterable") => (d, ix::async_iterable_widen),
            d if [
                named(self.cx, "AsyncIterator"),
                named(self.cx, "AsyncIterableIterator"),
            ]
            .contains(&d) =>
            {
                (named(self.cx, "AsyncIterator"), ix::async_iterator_widen)
            }
            _ => (named(self.cx, "Iterator"), ix::iterator_widen),
        };
        let Some(via) = via else {
            return Err(h);
        };
        let from = match self.cx.ty.kind(h.ty).clone() {
            // `IterableIterator<T, E>` extends `Iterator<T, E>`.
            TyKind::Dyn(d, args) if self.cx.is_iteration(d) => args,
            _ => match self.cx.find_impl(h.ty, via) {
                Some((_, args, _)) => args,
                None => return Err(h),
            },
        };
        let settled = |lw: &Self, t: TyId| !lw.cx.ty.has_error(t);
        if from.len() != 2
            || from[0] != to[0]
            || from[1] == to[1]
            || !settled(self, from[1])
            || !settled(self, to[1])
            || self.cx.error_outside(Some(to[1]), Some(from[1])).is_some()
        {
            return Err(h);
        }
        let span = h.span;
        let Some(f) = self.cx.hook_fn(&HOOKS[hook], span) else {
            return Err(h);
        };
        let targs = vec![from[0], from[1], to[1]];
        let given = self.cx.ty.intern(TyKind::Dyn(via, from));
        let mut h = self.try_coerce(h, given)?;
        self.force_move(&mut h);
        let made = self.cx.fn_info(f).ret;
        let t = self.cx.subst(made, &targs);
        let call = H::Call {
            callee: hir::Callee::Def(f, targs),
            args: vec![h],
        };
        let made = self.mk(call, t, span);
        self.try_coerce(made, exp)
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
