//! What an `await` takes out of the result of a promise that settled: its value, or the error it rejected
//! with, which goes on as a throw.

use velt_sema::hir::{self, TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{unit, FnLower};
use crate::vir::{self, Operand, Proj, Ty};

impl FnLower<'_, '_> {
    /// `check_result` of what an `await` gives.
    pub(super) fn check_awaited(&mut self, res: vir::Local, ret: TyId, err: TyId) -> Operand {
        self.error_from = crate::lower::errors::ErrorFrom::Awaited;
        let v = self.check_result(res, ret, err);
        self.error_from = crate::lower::errors::ErrorFrom::Call;
        v
    }

    /// [`check_awaited`](Self::check_awaited), or where `calm` says that the promise fulfills
    /// ([`calm_call`](Self::calm_call)), its value.
    pub(super) fn awaited_result(
        &mut self,
        res: vir::Local,
        ret: TyId,
        err: TyId,
        calm: bool,
    ) -> Operand {
        match calm && !self.cx.is_never(ret) {
            true => self.ok_result(res, ret, err),
            false => self.check_awaited(res, ret, err),
        }
    }

    /// Move the result out of a finished state (at `ptr + 0`); a `Result` from a throwing
    /// child is checked like a call result (error → handler or propagate).
    pub(super) fn take_result(
        &mut self,
        ptr: Operand,
        ret: TyId,
        throws: Option<TyId>,
        calm: bool,
    ) -> Operand {
        let base = self.operand_place(ptr, Ty::Ptr);
        match throws {
            Some(e) => {
                let rty = self.cx.intern(TyKind::Result(ret, e));
                let rv = self.cx.ty(rty);
                let t = self.copy_to_temp(Operand::Copy(proj(&base, Proj::Deref(rv))), rv);
                self.awaited_result(t, ret, e, calm)
            }
            None => match self.cx.ty(ret) {
                Ty::Unit => unit(),
                vt => self.own_value(Operand::Copy(proj(&base, Proj::Deref(vt))), ret),
            },
        }
    }

    /// Does the promise `e` gives surely fulfill, though others of its type reject? What an `await` of
    /// it throws is nothing by the same rule (can_throw/scan.rs `awaited`).
    pub(super) fn fulfills(&mut self, e: &hir::Expr) -> bool {
        use hir::{Callee, ExprKind as E, Intrinsic as I};
        let E::Call { callee, args } = &e.kind else {
            return false;
        };
        match (callee, args.as_slice()) {
            (Callee::Def(d, _), _) if self.cx.is_async_fn(*d) => self.calm_call(e),
            (Callee::Def(d, _), _) => matches!(self.cx.hir.def(*d),
                hir::Def::ExternFn(x) if x.is_async && x.host.is_none()),
            (Callee::Intrinsic(I::Sleep | I::YieldNow | I::PromiseAt), _) => true,
            (Callee::Intrinsic(I::PromiseAll | I::PromiseRace), [ps]) => match &ps.kind {
                E::ArrayLit(ps) | E::Tuple(ps) => ps.iter().all(|p| self.fulfills(p)),
                _ => false,
            },
            _ => false,
        }
    }
}
