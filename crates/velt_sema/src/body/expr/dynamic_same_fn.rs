//! A function read back from an `any` as a type that differs from its own in what it throws alone
//! (`() => Children`, whose result an `any` can't be tested for: a union of two array types,
//! #924). A conversion to a function type calls the function through `any` and converts the
//! result (`dynamic_as_fn`); where the result has no such conversion, only a function of exactly
//! that type was taken. What a function throws is inferred, so whether one is of the type depends
//! on code elsewhere: one that calls through `any` throws an `any` (`throws::any_calls`).
//!
//! The conversion function (`dynamic_fn_views`) then asks for each function type the program
//! holds as `any` that has the same parameters and result, and gives the closure `(a, …) =>
//! f(a, …)` over the one it is. What that throws goes to the type asked for, as what a function
//! called through `any` throws does (`Ctx::dynamic_fn_closures`).

use velt_common::Span;

use super::dynamic_fn_throws::closure_def;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind};
use crate::ctx::Ctx;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl Ctx<'_> {
    /// The function types the program holds as `any`, in the values it converts and their
    /// members.
    pub(super) fn fns_held_as_any(&mut self) -> Vec<TyId> {
        let mut out = vec![];
        for t in crate::any_iface_sites::held_types(self) {
            for f in self.fn_types_in(t) {
                if matches!(self.ty.kind(f), TyKind::FnPtr { .. }) && !self.has_type_params(f) {
                    out.push(f);
                }
            }
        }
        out.sort_unstable_by_key(|t| t.0);
        out.dedup();
        out
    }
}

impl FnCx<'_, '_> {
    /// The function the `any` in `f` holds as the function type `exp` with `n` parameters, where
    /// it is of one of the types `held` with the same parameters and result but for what they throw (module docs). `None`
    /// when there is no such type.
    pub(super) fn dynamic_as_same_fn(
        &mut self,
        f: hir::Expr,
        exp: TyId,
        n: usize,
        held: &[TyId],
    ) -> Option<hir::Expr> {
        let span = f.span;
        let rest = matches!(self.cx.ty.kind(exp), TyKind::FnPtr { rest: true, .. });
        let from = held.iter().copied();
        let from: Vec<TyId> = from
            .filter(|&h| h != exp && self.cx.same_but_errors(h, exp))
            .collect();
        let mut value = None;
        for from in from.into_iter().rev() {
            let Some((b, call)) = self.called_same(from, (exp, n, rest), span) else {
                continue;
            };
            let other = match value.take() {
                Some(v) => v,
                None => self.no_such_fn(exp, span),
            };
            value = Some(self.same_fn_or(&f, (from, b, call), exp, other));
        }
        value
    }

    /// The `any` in `f` as the function type `exp` with `n` parameters, whose calls may throw the
    /// `TypeError` of a conversion (`FnCx::rethrowing`): where it holds a function of these
    /// parameters and this result that throws nothing, that function called as it is, for nothing
    /// converts; else `other`.
    pub(super) fn throwing_nothing_or(
        &mut self,
        f: &hir::Expr,
        (exp, n, rest): (TyId, usize, bool),
        other: hir::Expr,
    ) -> hir::Expr {
        let mut from = self.cx.ty.kind(exp).clone();
        match &mut from {
            TyKind::FnPtr { throws, .. } if *throws != self.cx.ty.never => {
                *throws = self.cx.ty.never;
            }
            _ => return other,
        }
        let from = self.cx.ty.intern(from);
        match self.called_same(from, (exp, n, rest), f.span) {
            Some((b, call)) => self.same_fn_or(f, (from, b, call), exp, other),
            None => other,
        }
    }

    /// A local for a function of type `from`, and the closure `(a, …) => f(a, …)` over it as an
    /// `exp`. `None` when what it gives doesn't convert (the promise of a type whose `throws`
    /// names other errors).
    fn called_same(
        &mut self,
        from: TyId,
        (exp, n, rest): (TyId, usize, bool),
        span: Span,
    ) -> Option<(hir::LocalId, hir::Expr)> {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        self.cx.seed_dynamic_rejection(exp);
        let b = self.new_local("<same>", from, false, span, LocalKind::Bind);
        let own = self.mk(H::Local(b, hir::UseMode::Move), from, span);
        let call = self.forwarding(own, exp, (n, rest), |s, arrow, exp| {
            s.closure(arrow, Some(exp), true)
        });
        if mark.own_failed(self.cx) {
            self.cx.diags.truncate(diags);
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
            return None;
        }
        if let Some(d) = closure_def(&call) {
            self.cx.dynamic_fn_closures.insert(d);
        }
        Some((b, call))
    }

    /// `f`, an `any`, as an `exp`: `call` over the local `b` when it holds a function of type
    /// `from`, else `other`.
    fn same_fn_or(
        &mut self,
        f: &hir::Expr,
        (from, b, call): (TyId, hir::LocalId, hir::Expr),
        exp: TyId,
        other: hir::Expr,
    ) -> hir::Expr {
        let span = f.span;
        let mut read = f.clone();
        set_place_mode(&mut read, hir::UseMode::Borrow);
        let opt = self.cx.ty.option_of(from, hir::Nothing::Undefined);
        let exact = self.intrinsic(hir::Intrinsic::AnyToExact, vec![read], opt, span);
        let pat = |kind, ty| hir::Pat { kind, ty, span };
        let bind = pat(hir::PatKind::Binding(b, hir::UseMode::Move), from);
        let arm = |pat, body| hir::Arm {
            pat,
            guard: None,
            body,
        };
        let arms = vec![
            arm(pat(hir::PatKind::Some(Box::new(bind)), opt), call),
            arm(pat(hir::PatKind::None, opt), other),
        ];
        let m = H::Match {
            scrutinee: Box::new(exact),
            arms,
        };
        self.mk(m, exp, span)
    }

    /// Ends the program with the `TypeError` of a conversion to `exp`.
    fn no_such_fn(&mut self, exp: TyId, span: Span) -> hir::Expr {
        let msg = format!(
            "TypeError: the value is not a {} (it is a function of other parameter or result types)",
            self.cx.display(exp)
        );
        let msg = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span)
    }
}
