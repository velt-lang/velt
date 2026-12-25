//! Arguments that are copies sema made.

use velt_sema::hir;

use super::{FnLower, LkMode};
use crate::vir::{Operand, Place, Ty};

/// Is `e` a copy sema made (`Intrinsic::Transfer`)?
pub(super) fn transferred(e: &hir::Expr) -> bool {
    matches!(
        &e.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Transfer),
            ..
        }
    )
}

impl FnLower<'_, '_> {
    /// A copy sema made of what a `read` callback lends a call changing the caller's
    /// containers (`holder.fill(x.items.slice())`, caller_stores.rs): the call may keep it,
    /// counted by the counts outside read mode, so the call's own reference goes by those counts
    /// after it too. Read mode's would leave it counted: the reader no longer made it.
    pub(super) fn lent_copy(&mut self, a: &hir::Expr) -> Operand {
        let ty = self.sub(a.ty);
        let vt = self.cx.ty(ty);
        let v = self.consume(a);
        let p = match &v {
            Operand::Copy(p) if self.take_temp(&p.clone()) => p.clone(),
            _ => Place::local(self.copy_to_temp(v, vt)),
        };
        self.kept_drops.push((p.clone(), ty, LkMode::Deferred));
        match vt {
            Ty::Agg(_) => self.addr(p),
            _ => Operand::Copy(p),
        }
    }
}
