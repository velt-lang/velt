//! Module-level `let`s declared `weak` (`hir::GlobalDef::weak`; weak_fields.rs,
//! docs/internals/design/cycles.md "`weak T`"): the module state's slot holds the target's slot
//! in the weak core, as a `weak` local's storage does. Every read is `Intrinsic::WeakRead` of the
//! bare `Global(d)`; an assignment swaps slots; the initializer stores 0, then its value's slot;
//! and the state's drop at exit gives the slot up ([`build_module_drop`](FnLower::build_module_drop),
//! which drops the state slot by slot in place of the state tuple's drop glue). Module state is used by
//! the tasks that reach it one at a time, under the module lock, so the slot stays on one task at
//! a time.

use velt_sema::hir::{self, TyId};

use super::{FnLower, Work};
use crate::vir::{Function, Place, Terminator, Ty};

impl super::Cx<'_> {
    /// The read type of global `d` when it is a `weak` module `let`.
    pub(super) fn weak_global(&self, d: hir::DefId) -> Option<TyId> {
        match self.hir.def(d) {
            hir::Def::Global(g) if g.weak => Some(g.ty),
            _ => None,
        }
    }

    /// The drop of the module state, [`FnLower::build_module_drop`]: named by its role
    /// (`_Gmodule_drop`), not by the state tuple's type as its drop glue would be, so that it goes
    /// with the rest of the module state's functions into the program's own codegen unit.
    pub(super) fn module_drop_func(&mut self) -> crate::vir::FuncId {
        self.func(Work::ModuleDrop)
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The storage of the `weak` variable `e` names (a `weak` local, or a `weak` module `let`'s
    /// slot) and its read type; `None` for anything else.
    pub(super) fn weak_place(&mut self, e: &hir::Expr) -> Option<(Place, TyId)> {
        match e.kind {
            hir::ExprKind::Local(id, _) => {
                let read = self.info[id.0 as usize].weak?;
                Some((self.local_place(id), read))
            }
            hir::ExprKind::Global(d) => {
                let read = self.cx.weak_global(d)?;
                let slot = self
                    .slot_of(d)
                    .unwrap_or_else(|| super::ice("weak global without a slot"));
                Some((self.module_slot(slot), read))
            }
            _ => None,
        }
    }

    /// `(state: ptr)`: drop the module state at exit, slot by slot with the drop glue of its type,
    /// a `weak` module `let`'s slot giving its target's slot up. The last slot goes first, as a
    /// value's dispose reads variables declared before it more than later ones: those are there
    /// still, and before a slot whose drop may run any code the ones from it on count as not
    /// initialized any more, so reading one is a `ReferenceError` and never a value that is gone.
    pub(super) fn build_module_drop(cx: &'c mut super::Cx<'h>) -> Function {
        let slots = (cx.hir.module_state()).map(|m| m.slots.clone());
        let (slots, ty) = slots
            .zip(cx.module_state_ty())
            .unwrap_or_else(|| super::ice("a module drop without module state"));
        let mut lw = FnLower::bare(cx, vec![]);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        let vt = lw.cx.ty(ty);
        let base = super::operand::proj(&Place::local(state), crate::vir::Proj::Deref(vt));
        let tys = match lw.cx.kind(ty) {
            hir::TyKind::Tuple(ts) => ts,
            _ => super::ice("module state is not a tuple"),
        };
        for (i, (&d, &t)) in slots.iter().zip(&tys).enumerate().rev() {
            let i = i as u32;
            if lw.cx.left_out(i) {
                continue;
            }
            // Also a class of std's: a native handle's runs the release it was given.
            if !lw.cx.drop_runs_no_code(t) {
                lw.slots_ready(state, i128::from(i));
            }
            let p = lw.field_place(&base, ty, i);
            match lw.cx.weak_global(d) {
                Some(read) => lw.weak_field_drop(p, read),
                None => lw.drop_glue(p, t),
            }
        }
        lw.terminate(Terminator::Return(super::unit()));
        lw.finish("_Gmodule_drop".to_string(), vec![Ty::Ptr], Ty::Unit)
    }
}
