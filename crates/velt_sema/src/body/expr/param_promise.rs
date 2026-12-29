//! A promise held in a value whose type is a type parameter (`async function id<R>(r: R):
//! Promise<R> { return r; }` with an `any` that holds one), or yielded by an async generator, which
//! JavaScript awaits or adopts as any other (#6259, #6392). Only the instantiation knows whether an
//! `R` can hold a promise (`any`, `unknown`, `object`, `number | Promise<number>`), so the value is
//! asked, as `x instanceof Promise` asks it (`generic_instance.rs`): lowering answers for the types
//! that can't, and compiles nothing for them.
//!
//! What the promise rejects with is known as little as what a call through `any` throws, and is
//! treated as that (`throws::any_calls`): nothing is added to what the function throws in a program
//! that holds no throwing function and no rejecting promise as `any`, nor where such calls are off
//! (`throws::any_call_fns`), nor to a function no instance of which can hold a promise there
//! (`throws::held_params`). With one error type for all, a function no instance of which can hold one
//! loses the test once that is known.

use velt_common::Span;

use crate::body::{FnCx, LocalKind};
use crate::defs::ThrowSrc;
use crate::hir::{self, ExprKind as H, Intrinsic, LocalId, TyId, TyKind, UseMode};

/// The test of a value (module docs), and the promise where it holds.
pub(super) struct HeldPromise {
    test: hir::Expr,
    promise: hir::Expr,
}

impl FnCx<'_, '_> {
    /// Is `t` a type parameter, or one whose value may be missing (`R | undefined`)?
    fn is_param(&self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        matches!(self.cx.ty.kind(core), TyKind::Param(_))
    }

    /// The promise the variable `l` of type `t` may hold; `None` unless `t` is a type parameter
    /// (`is_param`) in the program's own code.
    pub(super) fn promise_in_param(
        &mut self,
        l: LocalId,
        t: TyId,
        span: Span,
    ) -> Option<HeldPromise> {
        if !self.is_param(t) || self.cx.scopes[self.module].is_std {
            return None;
        }
        let any = self.any_ty()?;
        let b = self.cx.ty.bool_;
        let read = self.mk(H::Local(l, UseMode::Borrow), t, span);
        let boxed = self.generic_as_any(read).ok()?;
        // Not in an `R` that is a promise type (`id(p)` of a `Promise<number>`): it is typed as the
        // promise, and stays it.
        let within = self.mk(H::Lit(hir::Lit::Bool(true)), b, span);
        let test = self.intrinsic(Intrinsic::AnyIsPromise, vec![boxed, within], b, span);
        let read = self.mk(H::Local(l, UseMode::Borrow), t, span);
        let boxed = self.generic_as_any(read).ok()?;
        let off = self.any_errors_kept();
        // Only where an instance can hold one (`throws::held_params`).
        let sites = &self.cx.fn_sites;
        let counted = sites.is_last() || sites.seeds.held_in.contains(&span);
        // With one error type it rejects as any promise does. The test goes again where no instance
        // can hold one.
        let one = crate::throws::common::common().types;
        let rejects = match one && !off || counted && !off && self.cx.any_calls_now() {
            true => any,
            false => self.cx.ty.never,
        };
        let to = self.cx.ty.promise_rejecting(t, rejects);
        let promise = self.cast_dynamic(boxed, to);
        if off {
            self.note_any_off();
        } else if one || !counted {
            self.cx.fn_sites.held_params.insert(span);
        } else {
            self.throw_src(ThrowSrc::AnyCall(span));
        }
        Some(HeldPromise { test, promise })
    }

    /// `test ? on_promise(promise) : els`, of type `ty`.
    pub(super) fn if_promise(
        &mut self,
        held: HeldPromise,
        on_promise: &mut dyn FnMut(&mut Self, hir::Expr) -> hir::Expr,
        els: hir::Expr,
        ty: TyId,
    ) -> hir::Expr {
        let span = els.span;
        let then = on_promise(self, held.promise);
        let kind = H::If {
            cond: Box::new(held.test),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, ty, span)
    }

    /// `return p` of the promise `p` held in a value of type `ty`, in an async function whose result is
    /// `ret`: adopted, as any returned promise is. Where nothing is left between the `return` and the
    /// end of the function that could tell (a `try`, a loop over an iterator), awaited in place, a
    /// step later than `return await p`: the function then has no variable for a promise in the
    /// instantiations that never have one.
    pub(super) fn return_held(
        &mut self,
        p: hir::Expr,
        (ty, ret): (TyId, TyId),
        span: Span,
    ) -> hir::Expr {
        if self.f.try_depth > 0 {
            return self.adopt(p, ret, span);
        }
        let v = self.awaiting(p, ty, span);
        self.after_step(true, v, span)
    }

    /// The `return h` of an async function or the `yield h` of an async generator, `h` a value of a
    /// type parameter alone (module docs), with `on_promise` of the promise it holds; `Err` gives
    /// `h` back for any other.
    pub(super) fn param_awaited(
        &mut self,
        h: hir::Expr,
        on_promise: &mut dyn FnMut(&mut Self, hir::Expr) -> hir::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        let (ty, span) = (h.ty, h.span);
        if !self.is_param(ty) {
            return Err(h);
        }
        let l = self.new_local("<held>", ty, false, span, LocalKind::Temp);
        let Some(held) = self.promise_in_param(l, ty, span) else {
            return Err(h);
        };
        let read = self.read_temp(l, ty, span);
        let value = self.if_promise(held, on_promise, read, ty);
        let stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Let {
                local: l,
                init: Some(h),
            },
            span,
        }];
        let b = super::accessor_rmw::block(stmts, Some(value), span);
        Ok(self.mk(H::Block(b), ty, span))
    }
}
