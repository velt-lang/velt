//! A generic call whose result is a bare type parameter `T`, expected as `R | undefined`
//! (`v = make(() => "made")` where `v` holds a `Map.get` result): as in TS, `T` is what the
//! arrow argument gives, `R`, so the call is an `R` and the assignment narrows `v` (#4966). The
//! expected result only hints at `T`; taken as it is, it made the arrow's result `R | undefined`.
//! An arrow whose result is that `T`, still unknown, is tried with `T = R`. It keeps `R` when
//! that check reports nothing of its own, else the expected `R | undefined` as before
//! (`make(() => m.get(k))`).

use velt_syntax::ast;

use super::args::{as_arrow, Callable};
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// `T` and `R` of a call to `c` expected as `exp`: its result is the bare type parameter
    /// `T`, and `exp` is an `R | undefined` (or `R | null`).
    pub(super) fn ret_core(&self, c: &Callable, exp: Option<TyId>) -> Option<(usize, TyId)> {
        let TyKind::Param(k) = *self.cx.ty.kind(c.ret) else {
            return None;
        };
        let core = self.cx.ty.core(exp?)?;
        Some((k as usize, core))
    }

    /// For arrow `arg` passed for a parameter of type `p_ty` returning `T` (`ret_core`), still
    /// unknown: `known[T]` is `R` when the arrow checks with that result.
    pub(super) fn arrow_result_core(
        &mut self,
        (arg, p_ty, owned): (&ast::Expr, TyId, bool),
        ret_core: Option<(usize, TyId)>,
        slots: &[Option<TyId>],
        known: &mut [Option<TyId>],
    ) {
        let Some((k, core)) = ret_core else {
            return;
        };
        let (Some(a), Some(None)) = (as_arrow(arg), slots.get(k)) else {
            return;
        };
        let TyKind::FnPtr { ret, .. } = self.cx.ty.kind(p_ty) else {
            return;
        };
        if !matches!(self.cx.ty.kind(*ret), TyKind::Param(j) if *j as usize == k) {
            return;
        }
        let mut tried = known.to_vec();
        tried[k] = Some(core);
        let expected = self.cx.subst_known(p_ty, &tried);
        if !matches!(self.cx.ty.kind(expected), TyKind::FnPtr { .. }) {
            return;
        }
        if self
            .trial_with(|s| s.closure(a, Some(expected), owned).ty)
            .is_some()
        {
            known[k] = Some(core);
        }
    }
}
