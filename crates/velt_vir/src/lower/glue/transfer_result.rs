//! The transfer of a promise's result to the task that awaits it (transfer.rs), as it is produced.

use velt_sema::hir::TyId;

use super::Glue;
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, unit, FnLower, Work};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// The function that transfers the result, a `slot`, of a promise that another task awaits. In a
    /// program that catches panics it drops one too that couldn't be handed over, which the promise's
    /// own drop would report where it is an error (std's sched_node_catch.velt `caughtTransfer`).
    pub(in crate::lower) fn result_transfer(&mut self, slot: TyId) -> Operand {
        let work = match self.cx.unwind_pads() {
            true => Work::Glue(Glue::TransferResult, slot),
            false => Work::Glue(Glue::TransferRoot, slot),
        };
        cfunc(self.cx.func(work))
    }

    pub(super) fn transfer_result_body(&mut self, p: vir::Local, ty: TyId) {
        let at = Operand::Copy(Place::local(p));
        let bits = self.rvalue_temp(Ty::U64, Rvalue::Cast(at.clone(), Ty::U64));
        let low = Rvalue::Binary(BinOp::BitAnd, bits, cint(1, Ty::U64));
        let low = self.rvalue_temp(Ty::U64, low);
        let drops = Rvalue::Binary(BinOp::Ne, low, cint(0, Ty::U64));
        let drops = self.rvalue_temp(Ty::Bool, drops);
        let (gone, go) = (self.new_block(), self.new_block());
        self.branch(drops, gone, go);
        self.switch_to(gone);
        let at = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, at, cint(-1, Ty::I64)),
        );
        let at = self.operand_place(at, Ty::Ptr);
        let vt = self.cx.ty(ty);
        self.drop_glue(proj(&at, Proj::Deref(vt)), ty);
        self.terminate(Terminator::Return(unit()));
        self.switch_to(go);
        self.transfer_root_body(p, ty);
    }
}
