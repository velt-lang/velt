//! The module state's copy glue (#5224): how a worker's isolate gets its own copy of the block
//! that holds every module-level `let` (module_state.rs), and how that copy is dropped.

use velt_sema::hir;

use super::cint;
use super::{Cx, FnLower, ScopeKind};
use crate::vir::{self, Const, Function, Operand, Place, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// `(dst: ptr, src: ptr, n: ptr)`: the module state's copy glue (#5224): each slot of block
    /// `src` below `n` (its initialized ones) cloned into the same slot of block `dst`, zeroed, and
    /// the clone transferred (its captured variables' cells its own). The
    /// caller (sched_isolate.velt) opens one transfer around it, so a value two slots reach is
    /// copied once. A `weak` module `let`'s slot stays empty: its value is not the copy's; so
    /// does a `workers.process` module's slot, which every isolate reaches in `main`'s block.
    /// With `src` 0 it drops the slots below `n` that a copy holds, in place of the block's drop
    /// (sched_isolate_blocks.velt `dropBlock`). Its three parameters are pointer-sized, as std's
    /// `addressCall3` passes its arguments (`n` too: on wasm32 a call by address of another type
    /// traps).
    pub(super) fn build_module_copy(cx: &mut Cx<'_>) -> Function {
        let slots: Vec<(u32, hir::DefId)> = (cx.hir.module_state()).map_or(vec![], |m| {
            let order = m.in_order().into_iter();
            order.map(|i| (i, m.slots[i as usize])).collect()
        });
        let mut lw = FnLower::bare(cx, vec![]);
        let dst = lw.new_local(Ty::Ptr, Some("dst".into()));
        let src = lw.new_local(Ty::Ptr, Some("src".into()));
        let n_word = lw.new_local(Ty::Ptr, Some("n".into()));
        let (dst, src) = (
            Operand::Copy(Place::local(dst)),
            Operand::Copy(Place::local(src)),
        );
        let n = Rvalue::Cast(Operand::Copy(Place::local(n_word)), Ty::U64);
        let n = lw.rvalue_temp(Ty::U64, n);
        lw.push_scope(ScopeKind::Block);
        let copied: Vec<(u32, hir::DefId)> = (slots.into_iter())
            .filter(|&(i, d)| lw.cx.weak_global(d).is_none() && !lw.cx.process_slot(i))
            .filter(|&(i, _)| !lw.cx.left_out(i))
            .collect();
        lw.drop_copied(dst.clone(), src.clone(), n.clone(), &copied);
        lw.own_fn_values();
        for (i, d) in copied {
            let hir::Def::Global(g) = lw.cx.hir.def(d) else {
                super::ice("module state slot is not a global")
            };
            let gty = lw.cx.canon(g.ty);
            // An object two slots reach, or one that reaches itself, is found in the transfer's map
            // (`Cx::copied_across`): these types cross here, whatever the program's tasks are given.
            lw.cx.note_transfer(gty);
            let below = Rvalue::Binary(
                vir::BinOp::Lt,
                cint(i128::from(lw.cx.state_key(i)), Ty::U64),
                n.clone(),
            );
            let below = lw.rvalue_temp(Ty::Bool, below);
            let (copy, next) = (lw.new_block(), lw.new_block());
            lw.branch(below, copy, next);
            lw.switch_to(copy);
            let from = lw.slot_in(src.clone(), i);
            let to = lw.slot_in(dst.clone(), i);
            lw.clone_into(from, to.clone(), gty);
            // A cloned closure still shares its captured variables' cells with the source:
            // transferring the copy gives it cells of its own, as `thread_copy` does.
            lw.transfer_in_place(to, gty);
            lw.goto(next);
            lw.switch_to(next);
        }
        lw.pop_scope();
        lw.terminate(Terminator::Return(super::unit()));
        lw.finish(
            super::MODULE_COPY.into(),
            vec![Ty::Ptr, Ty::Ptr, Ty::Ptr],
            Ty::Unit,
        )
    }

    /// The copy glue's drop of a copy (`src` 0, [`FnLower::build_module_copy`]): the `copied`
    /// slots of block `dst` below `n`, dropped, then a return; else on to the copy.
    fn drop_copied(
        &mut self,
        dst: Operand,
        src: Operand,
        n: Operand,
        copied: &[(u32, hir::DefId)],
    ) {
        let zero = Rvalue::Binary(vir::BinOp::Eq, src, Operand::Const(Const::int(0), Ty::Ptr));
        let zero = self.rvalue_temp(Ty::Bool, zero);
        let (drop, copy) = (self.new_block(), self.new_block());
        self.branch(zero, drop, copy);
        self.switch_to(drop);
        let ty = self.cx.module_state_ty();
        let ty = ty.unwrap_or_else(|| super::ice("module state copy without module state"));
        let tys = match self.cx.kind(ty) {
            hir::TyKind::Tuple(ts) => ts,
            _ => super::ice("module state is not a tuple"),
        };
        for &(i, _) in copied {
            let below = Rvalue::Binary(
                vir::BinOp::Lt,
                cint(i128::from(self.cx.state_key(i)), Ty::U64),
                n.clone(),
            );
            let below = self.rvalue_temp(Ty::Bool, below);
            let (one, next) = (self.new_block(), self.new_block());
            self.branch(below, one, next);
            self.switch_to(one);
            let p = self.slot_in(dst.clone(), i);
            self.drop_glue(p, tys[i as usize]);
            self.goto(next);
            self.switch_to(next);
        }
        self.terminate(Terminator::Return(super::unit()));
        self.switch_to(copy);
    }
}

impl Cx<'_> {
    /// Is slot `slot` one of a `workers.process` module's (`hir::ModuleState::process`)?
    pub(super) fn process_slot(&self, slot: u32) -> bool {
        (self.hir.module_state()).is_some_and(|m| m.process.binary_search(&slot).is_ok())
    }
}
