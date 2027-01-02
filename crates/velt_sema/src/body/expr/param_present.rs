//! `x!` of a `T | undefined` (or `| null`) of a type parameter `T` (#5862). TypeScript trusts it;
//! Velt checks it, as outside generic code, but only where the instance's `T` can't hold the
//! value: `m.get(k)!` of a `Map<string, T>` gives `undefined` at `T = unknown`, as `m.get(k) as T`
//! does (`param_present_assertion`).

use velt_common::Span;

use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, Nothing, PatKind as P, TyId};

impl FnCx<'_, '_> {
    /// `x!` of an option `h`: its value, or a stop with `msg` (`checked_present`). Of a type
    /// parameter `T`'s, the match keeps its two arms, so an instance whose `T` can't hold the
    /// nothing keeps the code of any other `x!`; where it can ([`Self::holds_nothing`]), a present
    /// value that is a nothing itself is taken by an arm of its own, and a missing one gives `T`'s.
    pub(crate) fn non_null_present(
        &mut self,
        h: hir::Expr,
        msg: &str,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let sty = h.ty;
        let core = (self.cx.ty.core(sty)).filter(|&c| self.type_param(c));
        let mut h = self.checked_present(h, msg, exp, keep, span);
        let Some(core) = core.filter(|&c| c == h.ty) else {
            return h;
        };
        let H::Match { arms, .. } = &mut h.kind else {
            return h;
        };
        let [value, stop] = arms.as_mut_slice() else {
            return h;
        };
        let H::Local(_, mode) = value.body.kind else {
            return h;
        };
        let cond = self.holds_nothing(core, span);
        let mut added = vec![];
        // Only a value that may be a nothing itself has a guard (`present_guard`).
        if value.guard.is_some() {
            let l = self.new_local("<nothing>", core, false, span, LocalKind::Bind);
            let bind = self.pat(P::Binding(l, mode), core, span);
            added.push(hir::Arm {
                pat: self.present_pat(bind, sty, span),
                guard: Some(Box::new(cond.clone())),
                body: self.mk(H::Local(l, mode), core, span),
            });
        }
        let last = match self.cx.ty.nothing_of(sty) {
            Some(Nothing::Both) => {
                added.push(hir::Arm {
                    pat: self.one_nothing_pat(Nothing::Null, sty, span),
                    guard: Some(Box::new(cond.clone())),
                    body: self.own_nothing(Nothing::Null, core, span),
                });
                Nothing::Undefined
            }
            n => n.unwrap_or(Nothing::Undefined),
        };
        let own = self.own_nothing(last, core, span);
        let panic = stop.body.clone();
        stop.body = self.either(cond, own, panic, core, span);
        arms.splice(1..1, added);
        h
    }

    fn type_param(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), hir::TyKind::Param(_))
    }

    /// `cond ? then : els` of type `ty`.
    fn either(
        &mut self,
        cond: hir::Expr,
        then: hir::Expr,
        els: hir::Expr,
        ty: TyId,
        span: Span,
    ) -> hir::Expr {
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, ty, span)
    }

    /// May the instance's `T` (`core`) hold a nothing, known when lowering: `HoldsNull(T)`
    /// (`U | undefined`, `U | null`), or `HoldsDynamic(T) && MayHoldPrimitive(T)` (`unknown`,
    /// `any`; not an `any[]`)? Which one, [`Self::own_nothing`] tests.
    fn holds_nothing(&mut self, core: TyId, span: Span) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let ask = |i: Intrinsic| {
            let probe = self.intrinsic(Intrinsic::NullAs, vec![], core, span);
            self.intrinsic(i, vec![probe], b, span)
        };
        let holds = ask(Intrinsic::HoldsNull);
        let (dynamic, value) = (
            ask(Intrinsic::HoldsDynamic),
            ask(Intrinsic::MayHoldPrimitive),
        );
        if self.any_ty().is_none() {
            return holds;
        }
        let logical = |op, lhs, rhs| H::Logical {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        };
        let dynamic = self.mk(logical(hir::LogicOp::And, dynamic, value), b, span);
        self.mk(logical(hir::LogicOp::Or, holds, dynamic), b, span)
    }

    /// The nothing `n` as a `T` that may hold it. One with only the other nothing (`T = U | null`
    /// of an `undefined`) can't: a `TypeError`, as `undefined as U | null` from an `any` is, since
    /// the value never changes.
    fn own_nothing(&mut self, n: Nothing, core: TyId, span: Span) -> hir::Expr {
        match self.any_ty() {
            Some(any) => {
                let nothing = self.dynamic_nothing(n, any, span);
                self.cast_dynamic(nothing, core)
            }
            None => self.intrinsic(Intrinsic::NullAs, vec![], core, span),
        }
    }
}
