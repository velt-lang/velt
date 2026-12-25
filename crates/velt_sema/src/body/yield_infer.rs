//! The yield type of a generator function expression written without a result type and not
//! expected as a generator function type (`(async function* () { yield f(); })()`,
//! https://veltlang.com/docs/reference/functions/ "Generator function expressions"): as in
//! TypeScript, the type of the values its `yield`s give, joined as the values of an arrow's
//! `return`s are (`returns::common_type`), each converted to it once the body is checked. A
//! body without a `yield` value yields `void`.
//!
//! A declared generator without a result type (`function* f() { yield 1; }`, #6828) gets its
//! `Generator<T>` or `AsyncGenerator<T>` the same way from a first check of its body
//! (`driver::check_inferring`); `yield* xs` gives what the iterable `xs` does. In an expression a
//! `yield*` needs a written result type.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::returns::nothing_of_lit;
use super::{FnCx, Want};
use crate::ctx::Ctx;
use crate::defs::{FnKind, RetSource};
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, Nothing, TyId, TyKind};
use crate::visit::{self, VisitMut};

/// What the `yield`s of a body give.
#[derive(Clone, Default)]
pub(crate) struct Yields {
    /// The types of the values, with their places.
    values: Vec<(TyId, Span)>,
    /// What `yield null` and `yield undefined` add to the type, and where the first one is.
    nothing: Option<(Nothing, Span)>,
}

impl Ctx<'_> {
    /// `AsyncGenerator<t>` / `Generator<t>`: the result of a generator yielding `t` with no
    /// result type written.
    pub(crate) fn inferred_generator(&mut self, t: TyId, is_async: bool) -> TyId {
        let never = self.ty.never;
        if is_async {
            return self.async_generator_ty(t, never);
        }
        match self.generator_class() {
            Some(g) => self.ty.intern(TyKind::Adt(g, vec![t, never, never])),
            None => self.ty.error,
        }
    }
}

impl FnCx<'_, '_> {
    /// `yield arg` in a generator whose yield type is being inferred: the value as it is
    /// (an async generator's promise awaited), its type recorded.
    pub(super) fn yield_inferred(&mut self, arg: Option<&ast::Expr>, span: Span) -> hir::Expr {
        let v = match arg {
            // Its type is known with the others' (the body is checked again then).
            Some(a) if self.declared() && nothing_of_lit(a).is_some() => {
                let n = nothing_of_lit(a).expect("ICE: a nothing");
                self.cx.writes_undefined |=
                    n.has_undefined() && !self.cx.scopes[self.module].is_std;
                if let Some(y) = self.f.infer_yields.as_mut() {
                    let (had, at) = y.nothing.unwrap_or((n, span));
                    y.nothing = Some((had.join(n), at));
                }
                return self.unit_expr(span);
            }
            Some(a) => {
                // A value that takes its type from context (`[]`, an arrow) gets an earlier one's.
                let never = self.cx.ty.never;
                let hint = self.declared() && super::expr::deferred(a);
                let hint = (self.f.infer_yields.iter().filter(|_| hint))
                    .flat_map(|y| y.values.iter().map(|v| v.0))
                    .find(|t| *t != never);
                let h = self.expr(a, hint, Want::Move);
                let h = match self.f.is_async {
                    true => self.awaited_yield(h, None),
                    false => h,
                };
                self.widen_value(h)
            }
            None => self.unit_expr(span),
        };
        if let Some(y) = self.f.infer_yields.as_mut() {
            y.values.push((v.ty, span));
        }
        let kind = H::Call {
            callee: Callee::Intrinsic(Intrinsic::Yield),
            args: vec![v],
        };
        self.mk(kind, self.cx.ty.unit, span)
    }

    /// Is this the body of a declared generator, not of an expression?
    fn declared(&self) -> bool {
        self.f.kind != FnKind::Closure
    }

    /// The result of declared generator `def`, inferred from its checked body `block`, recorded
    /// as its signature.
    pub(super) fn inferred_gen_ret(&mut self, def: DefId, block: &mut hir::Block) {
        let at = self.cx.fn_info(def).name_span;
        let t = self.finish_inferred_yields(block, at);
        let ret = match t == self.cx.ty.error {
            true => t,
            false => self.cx.inferred_generator(t, self.f.is_async),
        };
        let info = self.cx.fn_info_mut(def);
        info.ret = ret;
        info.ret_source = RetSource::Known;
    }

    /// `yield* arg` in a generator whose yield type is being inferred: in a declared one, a loop
    /// of `yield`s; in an expression, reported.
    pub(super) fn yield_star_inferred(&mut self, arg: Option<&ast::Expr>, span: Span) -> hir::Expr {
        if let (Some(a), true) = (arg, self.declared()) {
            return self.yield_star(a, span);
        }
        self.cx.error(
            Diagnostic::error(
                "`yield*` in a generator function expression needs its result type written",
                span,
            )
            .with_note("TypeScript infers it; Velt infers the yield type only from `yield` values; write the result type (`function* (): Generator<T> { ... }`, `async function* (): AsyncGenerator<T> { ... }`)"),
        );
        self.error_expr(span)
    }

    /// The yield type of the body `block` whose yields were recorded (module docs); converts
    /// every yielded value to it.
    pub(crate) fn finish_inferred_yields(&mut self, block: &mut hir::Block, span: Span) -> TyId {
        let Yields {
            values: recorded,
            nothing,
        } = self.f.infer_yields.take().unwrap_or_default();
        let (never, error) = (self.cx.ty.never, self.cx.ty.error);
        let mut tys: Vec<TyId> = vec![];
        for (t, _) in &recorded {
            if *t != never && !tys.contains(t) {
                tys.push(*t);
            }
        }
        if tys.contains(&error) {
            return error;
        }
        let at = recorded.first().map_or(span, |(_, s)| *s);
        let t = match tys.as_slice() {
            [] => self.cx.ty.unit,
            [t] => *t,
            _ => self.common_type(&tys, at),
        };
        if let Some((n, at)) = nothing.filter(|_| t != error) {
            let values = if tys.is_empty() { vec![] } else { vec![t] };
            return self.cx.union_with(&values, Some(n), at);
        }
        if recorded.iter().any(|(y, _)| *y != t) {
            visit::block(block, &mut CoerceYields { fcx: self, to: t });
        }
        t
    }
}

/// Converts the value of every `yield` of a body to the inferred yield type.
struct CoerceYields<'f, 'a, 'm> {
    fcx: &'f mut FnCx<'a, 'm>,
    to: TyId,
}

impl VisitMut for CoerceYields<'_, '_, '_> {
    fn expr(&mut self, e: &mut hir::Expr) {
        let H::Call {
            callee: Callee::Intrinsic(Intrinsic::Yield),
            args,
        } = &mut e.kind
        else {
            return;
        };
        let Some(v) = args.first_mut() else {
            return;
        };
        if v.ty != self.to {
            let placeholder = self.fcx.mk(H::Lit(hir::Lit::Unit), self.to, v.span);
            let h = std::mem::replace(v, placeholder);
            *v = self.fcx.coerce(h, self.to);
        }
    }
}
