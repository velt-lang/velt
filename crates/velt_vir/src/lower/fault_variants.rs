//! The `TypeError`s `Proxy` and `Reflect` raise themselves (#3917; owner decision for #4651's
//! second attempt): runtime faults, as a write to a frozen value is (frozen_mark.rs). A `catch`
//! of the function making the call takes one; anywhere else the program stops, as before. Each
//! function of velt_common `std_hooks::FAULT_VARIANTS` stops the program with its `TypeError`;
//! its variant (the same parameters and passing modes) throws it instead. A call of the function
//! from a program's code, where the innermost `catch` of the calling function takes everything
//! the variant throws (the `TypeError`, and a trap's errors it passes on), calls the variant:
//! the error reaches that `catch`. The `TypeError` of a refused write or `delete` also leaves a
//! function that throws it, without a `catch` of its own (`FnLower::leaves_with_faults`). Every
//! other call is the code it was.

use velt_sema::hir::{self, DefId, TyId};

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
        let variant = velt_common::std_hooks::fault_variant(name)?;
        let v = self.cx.std_hook_if_loaded(variant)?;
        let throws = self.cx.call_sig(self.cx.fn_def(v)).1?;
        let refuses = velt_common::std_hooks::refused_trap(name).is_some();
        let leaves = || self.leaves_with_faults().filter(|_| refuses);
        let to = self.innermost_catch().unwrap_or_else(leaves)?;
        if !self.takes_error(to, throws) || !self.same_modes(def, v) {
            return None;
        }
        Some(self.call_def(v, targs.to_vec(), vec![], args))
    }

    /// Does the `TypeError` of a write an object refuses, through a record that views it or through
    /// `any` (velt_sema `FnCx::view_refusal_src`), reach a `catch` of this function or leave it?
    pub(super) fn routes_view_refusal(&mut self) -> bool {
        if !self.user_body || self.dead() {
            return false;
        }
        let Some(to) = self.innermost_catch().unwrap_or(self.throws) else {
            return false;
        };
        self.type_error_def()
            .is_some_and(|(_, te)| self.takes_error(to, te))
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
    fn same_modes(&self, a: DefId, b: DefId) -> bool {
        let modes = |d: DefId| -> Vec<hir::PassMode> {
            (self.cx.fn_def(d).params.iter()).map(|p| p.mode).collect()
        };
        modes(a) == modes(b)
    }
}
