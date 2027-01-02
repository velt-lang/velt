//! The `TypeError`s `Proxy` and `Reflect` raise themselves (#3917; owner decision for #4651's
//! second attempt): runtime faults, as a write to a frozen value is (frozen_mark.rs). A `catch`
//! of the function making the call takes one; anywhere else the program stops, as before. Each
//! function of velt_common `std_hooks::FAULT_VARIANTS` stops the program with its `TypeError`;
//! its variant (the same parameters and passing modes) throws it instead. A call of the function
//! from a program's code, where the innermost `catch` of the calling function, or with one error
//! type for all the function's caller, takes everything
//! the variant throws (the `TypeError`, and a trap's errors it passes on), calls the variant:
//! the error reaches that `catch`. The `TypeError` of a refused write or `delete` also leaves a
//! function that throws it, without a `catch` of its own (`FnLower::leaves_with_faults`). Every
//! other call is the code it was.
//!
//! The `RangeError`s of std's methods (`RANGE_FAULTS`, #4186: `s.repeat(-1)`) go the same way.

use velt_sema::hir::{self, DefId, Expr, ExprKind as E, Lit, PassMode, TyId, TyKind};

use super::{FnLower, ScopeKind};
use crate::vir::Operand;

impl FnLower<'_, '_> {
    /// The call of the function `def` named `name` with `args`, as its variant (module docs);
    /// `None` where the call is made as it is written.
    pub(super) fn fault_variant_call(
        &mut self,
        def: DefId,
        targs: &[TyId],
        name: &str,
        args: &[hir::Expr],
    ) -> Option<Operand> {
        if !self.user_body || self.dead() {
            return None;
        }
        use velt_common::std_hooks::{fault_variant, range_fault};
        let v = match range_fault(name) {
            // Checked where sema found such a call in a `try`.
            Some(f) => self.cx.std_hook_live(f.variant)?,
            None => self.cx.std_hook_if_loaded(fault_variant(name)?)?,
        };
        let throws = self.cx.call_sig(v, targs).1?;
        let refuses = velt_common::std_hooks::refused_trap(name).is_some();
        // (With one error type for all each of them may: can_throw/ counts the call.)
        let leaves = refuses || self.cx.hir.types().one_error.is_some();
        let to = match self.innermost_catch() {
            Some(to) => to,
            None => self.leaves_with_faults().filter(|_| leaves),
        }?;
        if !self.takes_error(to, throws) || !self.same_modes(def, v) {
            return None;
        }
        Some(self.call_def(v, targs.to_vec(), vec![], args))
    }

    /// Does the `TypeError` of a write an object refuses, through a record that views it
    /// (velt_sema `FnCx::view_refusal_src`), reach a `catch` of this function or leave it?
    pub(super) fn routes_view_refusal(&mut self) -> bool {
        if !self.user_body || self.dead() {
            return false;
        }
        let Some((_, te)) = self.type_error_def() else {
            return false;
        };
        let to = (self.innermost_catch()).unwrap_or_else(|| self.may_leave(Some(te)));
        to.is_some_and(|to| self.takes_error(to, te))
    }

    /// Is there a `catch` of this function around this point, or one that takes nothing?
    pub(super) fn in_try(&self) -> bool {
        self.innermost_catch().is_some()
    }

    /// The error type of the innermost `catch` of this function around this point (`finally`
    /// blocks see the scopes their edge leaves out, `type_error_routed`'s search); `Some(None)`: one
    /// that takes nothing, `None`: none.
    fn innermost_catch(&self) -> Option<Option<TyId>> {
        let scopes = self.scopes.iter().enumerate().rev();
        let mut inside = scopes.filter(|(i, _)| !self.left_by_edge(*i));
        inside.find_map(|(_, s)| match &s.kind {
            ScopeKind::Try { ty, .. } => Some(Some(*ty)),
            ScopeKind::Uncaught | ScopeKind::CatchesNothing => Some(None),
            _ => None,
        })
    }

    /// Do functions `a` and `b` take their parameters the same ways (the hook table holds both
    /// to the same modes; this keeps a call of one lowered as the other's sound regardless)?
    /// A number's method borrows its `this`, which is passed as a hook's number is.
    fn same_modes(&self, a: DefId, b: DefId) -> bool {
        let modes = |d: DefId| -> Vec<hir::PassMode> {
            let mode = |p: &hir::Param| match self.cx.kind(p.ty) {
                TyKind::Int(_) | TyKind::Float(_) if p.mode == PassMode::Borrow => PassMode::Copy,
                _ => p.mode,
            };
            self.cx.fn_def(d).params.iter().map(mode).collect()
        };
        modes(a) == modes(b)
    }
}

/// May the call of `f` with `args` raise an error of std's own: that of an argument
/// out of range, not with a literal it takes, or one of `Proxy` and `Reflect`?
pub(in crate::lower) fn ranged(f: &hir::FnDef, args: &[Expr]) -> bool {
    use velt_common::std_hooks::{fault_variant, literal_passes, range_fault};
    fn literal(e: &Expr) -> Option<u128> {
        match &e.kind {
            E::Lit(Lit::Int(v)) => Some(v.get()),
            E::Lit(Lit::Float(v)) => {
                (*v >= 0.0 && v.fract() == 0.0 && *v < 1e9).then_some(*v as u128)
            }
            E::Cast(e) | E::WrapSome(e) => literal(e),
            _ => None,
        }
    }
    fault_variant(&f.name).is_some()
        || range_fault(&f.name)
            .is_some_and(|r| !literal_passes(r, &args.iter().map(literal).collect::<Vec<_>>()))
}
