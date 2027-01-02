//! The initializer of one module-level value (module_state.rs): part of the whole block's in most
//! programs, a function of its own for `velt dev`, whose reloads run a changed one over the value of
//! the running program (std/lang/hooks/module_blocks.velt `takeOver`).

use velt_sema::hir;

use super::flags::FlagScan;
use super::hook_calls as hooks;
use super::{cint, Cx, FnLower, ScopeKind};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{
    self, BinOp, Const, Function, Operand, Place, Rvalue, StaticData, StaticId, Terminator, Ty,
};

/// The functions that reach the module state's block for all the others, each through one call that is given the
/// program's descriptor first: for a slot, for a slot of a `workers.process` module, for the whole block. Whoever
/// that call goes to (a hook of std, its entry in a library, one for workers with a copy of the state), `velt dev`
/// finds the module state by these names.
pub const MODULE_ACCESS: [&str; 3] = ["_Gmodule_state", "_Gmodule_state_process", "_Gmodule_block"];

/// The function that copies the block for a worker, in a program whose workers have copies.
pub const MODULE_COPY: &str = "_Gmodule_copy";

/// The symbol of the initializer of a slot (`Work::ModuleSlot`), before its key.
pub const SLOT_INIT: &str = "_Gmodule_slot_";

/// The name behind the word that holds a reload's request (`tls::stable_id` of it is the word's):
/// the address of its record, or 0. The record's words are std's (module_blocks.velt): the ones an
/// initializer that throws reads and writes are at these offsets.
pub const REFRESH: &str = "velt.lower.module_refresh";
const REFRESH_RUNNING: i128 = 24;
const REFRESH_THREW: i128 = 32;

impl Cx<'_> {
    /// The word that holds the reload's request to run changed initializers again ([`REFRESH`]):
    /// one for all versions of a session. Memoized under a key no content has (alignment 0).
    pub(super) fn refresh_word(&mut self) -> StaticId {
        let key = (b"module refresh".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            relocs: vec![],
            mutable: Some(crate::tls::stable_id(REFRESH)),
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }
}

impl FnLower<'_, '_> {
    /// Evaluates the initializer of slot `i`, the global `d`, into its place in the block at `state`
    /// (what was there is not dropped). An error it throws ends the process (`Uncaught`), but in
    /// a reload's run of it ([`Self::exit_initializer`]). Gives the slot's place, if it was filled.
    pub(super) fn init_slot(&mut self, d: hir::DefId, i: u32, state: vir::Local) -> Option<Place> {
        let hir::Def::Global(g) = self.cx.hir.def(d) else {
            super::ice("module state slot is not a global")
        };
        self.cx.assert_live(d);
        self.push_scope(ScopeKind::Uncaught);
        self.push_scope(ScopeKind::Block);
        // An imported module's top-level statements are a call of a throwing function
        // (sema `module_scripts`), like any initializer that may throw.
        self.init_flagged = match velt_sema::rebase_detached_locals(&g.init, 0) {
            Some((_, n)) => FlagScan::flagged_in(self.cx.hir, &g.init, n as usize),
            None => vec![],
        };
        // Each initializer numbers its locals from 0.
        self.forget_locals();
        let v = self.consume(&g.init);
        // A `weak` module `let`'s slot takes its value's slot (weak_globals.rs); the block
        // starts zeroed, a null slot.
        let weak = self.cx.weak_global(d);
        let v = match weak {
            Some(_) => v,
            None => {
                let gty = self.cx.canon(g.ty);
                self.detach(v, gty)
            }
        };
        let mut filled = None;
        if !self.dead() {
            let p = self.slot_in(Operand::Copy(Place::local(state)), i);
            filled = Some(p.clone());
            match weak {
                Some(read) => self.weak_store(p, v, read),
                None => self.store(p, v),
            }
        }
        self.pop_scope();
        self.pop_scope();
        filled
    }

    /// What is known of the locals of the initializer before says nothing about those of the next one,
    /// which have the same numbers: everything kept by a local's number is forgotten. (What is kept of
    /// a whole body, its `changed` variables and the like, an initializer has none of. Its `info` is
    /// written anew where a local is declared.)
    fn forget_locals(&mut self) {
        self.init_lent.clear();
        self.frozen.clear();
        self.ref_bindings.clear();
        self.refers.clear();
        self.known_fns.clear();
        self.made_here.clear();
        self.str_datas.clear();
        self.closure_written.clear();
        self.const_closures.clear();
        self.direct_siblings.clear();
        self.caller_bound.clear();
        self.kept_now.clear();
        self.rest_took.clear();
        self.named_again.clear();
        self.spread_vars.clear();
        self.origins.clear();
    }

    /// `(state: ptr)`: [`Self::init_slot`] of slot `i` alone (`Work::ModuleSlot`).
    pub(super) fn build_module_slot(cx: &mut Cx<'_>, i: u32) -> Function {
        let slot = (cx.hir.module_state()).and_then(|m| m.slots.get(i as usize).copied());
        let d = slot.unwrap_or_else(|| super::ice("an initializer of no module state slot"));
        let mut lw = FnLower::bare(cx, vec![]);
        lw.init_locals = Some(0);
        lw.in_module_slot = true;
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        if !lw.cx.left_out(i) && !lw.cx.slot_awaits(i) {
            lw.push_scope(ScopeKind::Block);
            lw.init_slot(d, i, state);
            lw.pop_scope();
        }
        lw.terminate(Terminator::Return(super::unit()));
        let key = lw.cx.state_key(i);
        lw.finish(format!("{SLOT_INIT}{key}"), vec![Ty::Ptr], Ty::Unit)
    }

    /// `(state: ptr)`: drops slot `i` alone (`Work::ModuleSlotDrop`).
    pub(super) fn build_module_slot_drop(cx: &mut Cx<'_>, i: u32) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        if !lw.cx.left_out(i) {
            lw.drop_slot(i, state);
        }
        lw.terminate(Terminator::Return(super::unit()));
        let key = lw.cx.state_key(i);
        lw.finish(format!("_Gmodule_drop_slot_{key}"), vec![Ty::Ptr], Ty::Unit)
    }

    /// In a module state slot's initializer (`Work::ModuleSlot`): the address of the reload's record
    /// when it runs over the value of a running program (std's module_blocks.velt `takeOver`), else 0.
    fn running_over(&mut self) -> Operand {
        let load = |lw: &mut Self, p: Operand| {
            let load = AtomicCall::Load {
                bits: 64,
                order: Order::Relaxed,
            };
            lw.atomic_call(load, vec![p])
        };
        let word = self.cx.refresh_word();
        let r = load(self, Operand::Const(Const::Static(word), Ty::Ptr));
        let out = Place::local(self.copy_to_temp(cint(0, Ty::U64), Ty::U64));
        let (some, over, done) = (self.new_block(), self.new_block(), self.new_block());
        let any = Rvalue::Binary(BinOp::Ne, r.clone(), cint(0, Ty::U64));
        let any = self.rvalue_temp(Ty::Bool, any);
        self.branch(any, some, done);
        self.switch_to(some);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(r.clone(), Ty::Ptr));
        let at = Rvalue::Binary(BinOp::PtrAdd, p, cint(REFRESH_RUNNING, Ty::U64));
        let at = self.rvalue_temp(Ty::Ptr, at);
        let on = load(self, at);
        let on = Rvalue::Binary(BinOp::Ne, on, cint(0, Ty::U64));
        let on = self.rvalue_temp(Ty::Bool, on);
        self.branch(on, over, done);
        self.switch_to(over);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Before an uncaught error is written: only the first is, and another thread's waits for the
    /// process to end, which an initializer that a reload runs again doesn't do.
    pub(super) fn claim_report(&mut self) {
        if !self.in_module_slot {
            hooks::uncaught_report(self).emit(self);
            return;
        }
        let r = self.running_over();
        let first = Rvalue::Binary(BinOp::Eq, r, cint(0, Ty::U64));
        let first = self.rvalue_temp(Ty::Bool, first);
        let (claim, next) = (self.new_block(), self.new_block());
        self.branch(first, claim, next);
        self.switch_to(claim);
        hooks::uncaught_report(self).emit(self);
        self.goto(next);
        self.switch_to(next);
    }

    /// The end of an initializer whose error was reported: the process's, with 1, but where a
    /// reload runs the initializer again, which is told and keeps the value the slot has.
    pub(super) fn exit_initializer(&mut self) {
        if !self.in_module_slot || self.dead() {
            return self.exit_uncaught();
        }
        let r = self.running_over();
        let over = Rvalue::Binary(BinOp::Ne, r.clone(), cint(0, Ty::U64));
        let over = self.rvalue_temp(Ty::Bool, over);
        let (back, end) = (self.new_block(), self.new_block());
        self.branch(over, back, end);
        self.switch_to(back);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(r, Ty::Ptr));
        let threw = Rvalue::Binary(BinOp::PtrAdd, p, cint(REFRESH_THREW, Ty::U64));
        let threw = self.rvalue_temp(Ty::Ptr, threw);
        let store = AtomicCall::Store {
            bits: 64,
            order: Order::Relaxed,
        };
        self.atomic_call(store, vec![threw, cint(1, Ty::U64)]);
        self.terminate(Terminator::Return(super::unit()));
        self.switch_to(end);
        self.exit_uncaught();
    }
}
