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

    /// The type of the values of slot `i` of the module state.
    fn slot_ty(&mut self, i: u32) -> TyId {
        let state = self.module_state_ty();
        match state.map(|t| self.kind(t)) {
            Some(hir::TyKind::Tuple(ts)) => ts[i as usize],
            _ => super::ice("module state is not a tuple"),
        }
    }

    /// Has slot `i` something to drop, whatever value it holds?
    fn slot_drops(&mut self, i: u32) -> bool {
        let d = (self.hir.module_state()).and_then(|m| m.slots.get(i as usize).copied());
        let t = self.slot_ty(i);
        d.is_some_and(|d| self.weak_global(d).is_some()) || self.needs_drop(t)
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
        let slots = (cx.hir.module_state()).map_or(vec![], |m| m.in_order());
        let mut lw = FnLower::bare(cx, vec![]);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        for i in slots.into_iter().rev() {
            if !lw.cx.jit {
                if !lw.cx.left_out(i) {
                    lw.drop_slot(i, state);
                }
                continue;
            }
            // A function each, as the initializers are (module_slot.rs): this one stays as it is
            // when a reload needs a slot that was left out. Its type says whether it has one.
            if lw.cx.slot_drops(i) {
                let f = lw.cx.func(super::Work::ModuleSlotDrop(i));
                let args = vec![crate::vir::Operand::Copy(Place::local(state))];
                lw.call(crate::vir::Callee::Func(f), args, None, false);
            }
        }
        lw.terminate(Terminator::Return(super::unit()));
        lw.finish("_Gmodule_drop".to_string(), vec![Ty::Ptr], Ty::Unit)
    }

    /// Drops slot `i` of the module state at `state`.
    pub(super) fn drop_slot(&mut self, i: u32, state: crate::vir::Local) {
        let slot = (self.cx.hir.module_state()).and_then(|m| m.slots.get(i as usize).copied());
        let (d, ty) = slot
            .zip(self.cx.module_state_ty())
            .unwrap_or_else(|| super::ice("the drop of no module state slot"));
        let vt = self.cx.ty(ty);
        let base = super::operand::proj(&Place::local(state), crate::vir::Proj::Deref(vt));
        let t = self.cx.slot_ty(i);
        // Also a class of std's: a native handle's runs the release it was given.
        if !self.cx.drop_runs_no_code(t) {
            self.slots_ready(state, i128::from(self.cx.state_key(i)));
        }
        let p = self.field_place(&base, ty, i);
        match self.cx.weak_global(d) {
            Some(read) => self.weak_field_drop(p, read),
            None => self.drop_glue(p, t),
        }
    }
}
