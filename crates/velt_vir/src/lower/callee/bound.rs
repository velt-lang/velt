//! A call through a fixed function bound after type arguments are known.
//! Sema puts the function in an any, then either takes it back at exactly
//! the bound or makes a forwarding closure (generic_conversions.rs).
//! When the parameters agree, a different scalar result alone needs
//! neither the box for the function nor a call through the adapter.

use crate::lower::closure::fn_wrappers::Wrapper;
use crate::lower::{unit, FnLower};
use crate::vir::{Operand, Place};
use velt_sema::hir::{
    self, Callee, Expr, ExprKind as H, Intrinsic, PatKind, StmtKind, TyId, TyKind,
};

impl FnLower<'_, '_> {
    /// Use the actual signature, including its return and error convention.
    pub(super) fn bound_call(
        &mut self,
        f: &Expr,
        args: &[Expr],
        ty: TyId,
        used: bool,
    ) -> Option<Operand> {
        let H::Block(b) = &f.kind else { return None };
        let (local, init) = binding(b)?;
        let H::ToDyn { expr, impl_index } = &init.kind else {
            return None;
        };
        let H::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args: shared,
        } = &expr.kind
        else {
            return None;
        };
        if !self.cx.is_any_impl(*impl_index)
            || !matches!(self.cx.raw_kind(expr.ty), TyKind::Param(_))
            || self.ask.next
        {
            return None;
        }
        let (wrapper, held) = exact_or_forward(b.value.as_ref()?, local, f.ty)?;
        // A wrapper inside a closure may have been renumbered with
        // its enclosing locals. Compare the capture in the finished body.
        if !matches!(self.cx.fn_wrapper(wrapper), Some(Wrapper::CapturedAny))
            || self.cx.fn_def(wrapper).captures[0].outer != held
        {
            return None;
        }
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: false,
        } = self.kind(expr.ty)
        else {
            return None;
        };
        let TyKind::FnPtr {
            params: want,
            ret: target,
            throws: expected,
            rest: false,
        } = self.kind(f.ty)
        else {
            return None;
        };
        if params != want
            || params.len() != args.len()
            || target != ty
            || (throws != expected && self.cx.error_ty(Some(throws)).is_some())
        {
            return None;
        }

        // Results such as promises have work to do even when ignored
        // (any_box_declared starts them). Leave those to the adapter.
        let discard = matches!(self.cx.raw_kind(target), TyKind::Unit)
            || (!used
                && matches!(self.cx.raw_kind(target), TyKind::Dyn(i, _) if Some(*i) == self.cx.hir.unknown()));
        let scalar = matches!(
            self.cx.raw_kind(ret),
            TyKind::Unit | TyKind::Bool | TyKind::Float(_) | TyKind::Int(_)
        );
        if (!discard && target != self.cx.any_ty())
            || (!scalar && (!discard || !self.cx.is_dynamic(ret)))
        {
            return None;
        }
        // The box needed an owner. A direct call can borrow a local
        // through plain reads. Otherwise keep the share made before
        // evaluating arguments: an argument could replace the callee.
        let callee = match shared.as_slice() {
            [read] if self.borrow_bound_local(read, args) => read,
            _ => expr,
        };
        let v = self.call_indirect_in(callee, args, ret, false, true);
        if discard || self.dead() {
            // finish_call already registered any owned temporary for drop.
            return Some(unit());
        }
        // Only a call read as any needs its scalar result boxed.
        let vt = self.cx.ty(target);
        let out = self.temp(vt);
        self.any_box_into(v, ret, &Place::local(out));
        Some(self.owned_result(Some(out), target))
    }

    /// Narrowing a local to its present payload changes neither who
    /// holds it nor how long it lives. Keep the unwrap itself in the
    /// call, so its usual checks still run.
    fn borrow_bound_local(&self, read: &Expr, args: &[Expr]) -> bool {
        let local = match &read.kind {
            H::UnwrapSome(inner, hir::UseMode::Borrow) => inner.as_ref(),
            _ => read,
        };
        let H::Local(l, hir::UseMode::Borrow) = local.kind else {
            return false;
        };
        !self.info[l.0 as usize].in_cell
            && args.iter().all(|a| {
                matches!(a.kind, H::Local(..) | H::Lit(_))
                    && matches!(
                        self.cx.raw_kind(a.ty),
                        TyKind::Bool | TyKind::Float(_) | TyKind::Int(_)
                    )
            })
    }
}

/// A block containing just one initialized local.
fn binding(b: &hir::Block) -> Option<(hir::LocalId, &Expr)> {
    let [s] = b.stmts.as_slice() else { return None };
    match &s.kind {
        StmtKind::Let {
            local,
            init: Some(init),
        } => Some((*local, init)),
        _ => None,
    }
}

/// Recognize both arms: the function itself when the exact test succeeds,
/// and a wrapper over that same local otherwise.
fn exact_or_forward(e: &Expr, local: hir::LocalId, ty: TyId) -> Option<(hir::DefId, hir::LocalId)> {
    let H::Match { scrutinee, arms } = &e.kind else {
        return None;
    };
    let H::Call {
        callee: Callee::Intrinsic(Intrinsic::AnyToExact),
        args,
    } = &scrutinee.kind
    else {
        return None;
    };
    let [read] = args.as_slice() else { return None };
    let [yes, no] = arms.as_slice() else {
        return None;
    };
    let PatKind::Some(name) = &yes.pat.kind else {
        return None;
    };
    let PatKind::Binding(slot, _) = name.kind else {
        return None;
    };
    if !matches!(read.kind, H::Local(l, _) if l == local)
        || yes.guard.is_some()
        || no.guard.is_some()
        || name.ty != ty
        || !matches!(yes.body.kind, H::Local(l, _) if l == slot)
        || !matches!(no.pat.kind, PatKind::None)
    {
        return None;
    }
    let H::Block(b) = &no.body.kind else {
        return None;
    };
    let (held, v) = binding(b)?;
    let H::Closure(d) = b.value.as_ref()?.kind else {
        return None;
    };
    matches!(v.kind, H::Local(l, _) if l == local).then_some((d, held))
}
