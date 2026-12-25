//! Module state (module-level `let`s, hir_encodings.md "Module state"): every slot lives in the
//! process-wide block that `velt_module_state(&DESC)` returns, allocated and initialized by
//! `init` on the first access (rt_abi.md "Module state"). A program without module
//! state gets none of this.
//!
//! A program running on the executor in Velt reaches the block through its hooks
//! (`sched_module_*`, which keep the module lock among its workers); one that runs nothing on it
//! (no task or timer hook called: `Cx::sched_used`) through the runtime's entries, as without it,
//! and doesn't load the executor (velt_sema `lazy_std` `sched_hooks`, #2649 P3(a)). Which is
//! known once the rest of the program is built, so each access calls a small function
//! (`Work::ModuleAccess`), built last (`Cx::drain`).

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, ExprKind as E, StmtKind as S};

use super::cint;
use super::flags::FlagScan;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::record::{self, Say as _};
use super::whole::Whole;
use super::{Cx, FnLower, ScopeKind, Work};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{
    self, BinOp, Const, Function, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator,
    Ty,
};

/// The symbol of the initializer of slot `n` (`Work::ModuleSlot`), before `n`.
pub const SLOT_INIT: &str = "_Gmodule_slot_";

/// The name behind the word that holds a reload's request (`tls::stable_id` of it is the word's):
/// the address of its record, or 0. The record's words are std's (module_blocks.velt): the ones an
/// initializer that throws reads and writes are at these offsets.
pub const REFRESH: &str = "velt.lower.module_refresh";
const REFRESH_RUNNING: i128 = 24;
const REFRESH_THREW: i128 = 32;

/// An access of module state, one function each (`Work::ModuleAccess`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Access {
    /// `(slot: u64) -> ptr`: the block, to reach slot `slot` (checked to be initialized).
    State,
    /// `State` for a slot of a `workers.process` module (#5224): in a program with isolates the
    /// block `main` uses, under the module lock, also from a worker's isolate.
    Process,
    /// `() -> ptr`: the block, allocated and initialized on the first access, unchecked.
    Block,
    /// `(state: ptr, n: u64)`: slots up to `n` may be read from now on.
    Ready,
    /// `()`: the module lock, before a function's properties held as `any` are reached.
    Touch,
    /// `() -> u8`: the module lock before a `with`, `read` or `write` callback that may reach
    /// them; whether it was taken (1).
    With,
    /// `(took: u8)`: after that callback's unlock, the lock `With` took goes.
    WithEnd,
}

/// The item of hook `qualified` when it is one of the executor in Velt's task or timer hooks
/// (std/lang/hooks/sched, its module-state hooks excepted): a program calling one runs on the
/// executor.
pub(super) fn executor_task_hook(qualified: &str) -> Option<&str> {
    let item = qualified.strip_prefix("std/lang/hooks/sched::")?;
    (!item.starts_with("schedModule")).then_some(item)
}

impl Cx<'_> {
    /// Builds the queued functions. Module state's accesses, and the executor in Velt's exports,
    /// wait until `velt_main` is built (`main`: the second call), as whether the program runs on
    /// the executor is known then; the
    /// function releasing the static atomics at exit is built last of all: it releases the ones
    /// the program's code uses, which every other function has said by then.
    pub(super) fn drain(&mut self, main: bool) {
        loop {
            while let Some((fid, work)) = self.queue.pop_front() {
                if let (Work::ModuleAccess(_), Some(held)) = (&work, &mut self.held) {
                    held.push((fid, work));
                    continue;
                }
                if matches!(work, Work::StaticsDrop) && (!self.queue.is_empty() || self.held_any())
                {
                    self.queue.push_back((fid, work));
                    if self.queue.len() == 1 && self.held_any() {
                        break;
                    }
                    continue;
                }
                self.build_now(fid, &work);
            }
            match (main, self.held.take()) {
                (true, Some(held)) => {
                    if self.module_sched() {
                        self.seed_sched_exports();
                    }
                    self.queue.extend(held);
                }
                (true, None) if self.statics_drop() => {}
                (true, None) => {
                    // Every function is built: every descriptor a release site needed is made.
                    self.cycle_table_fill();
                    return;
                }
                (false, held) => {
                    self.held = held;
                    return;
                }
            }
        }
    }

    fn held_any(&self) -> bool {
        self.held.as_ref().is_some_and(|h| !h.is_empty())
    }

    /// Building definition `d`: is it std's `schedIsolateAsk`, which velt/task's
    /// `installOnWorkers` calls (#5224)? Then the program installs values on the workers, and its
    /// module state goes through the isolates' hooks, built after every other function.
    pub(super) fn note_isolates(&mut self, d: hir::DefId) {
        if self.isolates {
            return;
        }
        let mark = match self.isolate_mark {
            Some(m) => m,
            None => {
                let name = velt_common::std_hook!(sched_isolate_ask);
                let m = self.std_hook_if_loaded(name);
                self.isolate_mark = Some(m);
                m
            }
        };
        self.isolates = mark == Some(d);
    }

    /// Does the program run on the executor in Velt (a task or timer hook called)? Then module
    /// state goes through its hooks.
    pub(super) fn module_sched(&self) -> bool {
        // As the program's functions so far have it: what asks is built again.
        super::record::own("module_sched");
        self.sched_used || self.sched_tasks
    }

    /// The type of the program's module state (a tuple of its slots' types), each anonymous
    /// object type in it canonical (`canon`), as code that reads or writes a slot sees it: a
    /// global's type as sema erased it (`{ value: T }` at `number`, from `Rw<number>`) and a
    /// written type of the same shape are one type there (#4728).
    pub(super) fn module_state_ty(&mut self) -> Option<hir::TyId> {
        let ty = self.hir.module_state()?.ty;
        Some(self.canon(ty))
    }

    /// The word that holds the reload's request to run changed initializers again ([`REFRESH`]):
    /// one for all versions of a session. Memoized under a key no content has (alignment 0).
    fn refresh_word(&mut self) -> StaticId {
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

    /// The descriptor `{ size, align, init, drop, names, rest, refresh }` of the program's module
    /// state.
    fn module_desc(&mut self) -> StaticId {
        record::named("module", || ().say());
        if let Some(d) = self.module_desc {
            return d;
        }
        let _apart = record::apart();
        let ms = self
            .hir
            .module_state()
            .unwrap_or_else(|| super::ice("module state slot without module state"));
        let slots = ms.slots.clone();
        let ty = self
            .module_state_ty()
            .unwrap_or_else(|| super::ice("module state slot without module state"));
        // Each slot's name, NUL-terminated, for the `ReferenceError` of a slot read before its
        // initializer ran.
        let mut names = vec![];
        for &d in &slots {
            if let hir::Def::Global(g) = self.hir.def(d) {
                let short = g.name.rsplit("::").next().unwrap_or(&g.name);
                names.extend(short.bytes().filter(|&b| b != 0));
            }
            names.push(0);
        }
        let vt = self.ty(ty);
        let (size, align) = match vt {
            Ty::Agg(a) => (self.aggs[a.0 as usize].size, self.aggs[a.0 as usize].align),
            _ => super::ice("module state is not an aggregate"),
        };
        let (deferred, len) = (ms.deferred, ms.slots.len() as u32);
        let init = self.func(Work::ModuleInit(0, deferred));
        let drop = self.module_drop_func();
        let names = self.static_bytes(names, 1);
        let mut bytes = vec![0u8; 56];
        bytes[0..8].copy_from_slice(&(size as u64).to_le_bytes());
        bytes[8..16].copy_from_slice(&(align as u64).to_le_bytes());
        let mut relocs = vec![
            (16, Const::Func(init)),
            (24, Const::Func(drop)),
            (32, Const::Static(names)),
        ];
        // The root file's slots, for a block made for code swapped in (`velt dev`), whose
        // `main` does not run again: null when `init` does them all.
        if deferred < len {
            relocs.push((40, Const::Func(self.func(Work::ModuleInit(deferred, len)))));
        }
        // Where `velt dev` says which initializers a version runs again over the block of the one
        // before (velt_codegen_cl `dev/refresh.rs`); null in any other program.
        if self.jit {
            relocs.push((48, Const::Static(self.refresh_word())));
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes,
            align: 8,
            relocs,
            mutable: None,
            ..Default::default()
        });
        self.module_desc = Some(id);
        id
    }
}

impl FnLower<'_, '_> {
    /// Is `local` one of the locals of an expression checked outside any body being lowered
    /// (`init_locals`), declared where it is bound?
    pub(super) fn init_local(&self, local: hir::LocalId) -> bool {
        self.init_locals.is_some_and(|from| local.0 >= from)
    }

    /// `let local = init` in an expression checked outside any body (`init_locals`: a global's
    /// initializer, lowered by the module state's initializer, or a field initializer): the
    /// local belongs to no function body (each initializer numbers its own from 0), so it gets a
    /// fresh VIR local of the initializer's type here.
    pub(super) fn declare_init_local(&mut self, local: hir::LocalId, init: Option<&hir::Expr>) {
        let Some(e) = init else {
            super::ice("a `let` without an initializer in a global's initializer")
        };
        // A spread literal finished in it is told by its name (key_order_word.rs).
        let name = (e.finished_later()).then_some(velt_sema::key_order::SPREAD_RESULT);
        self.declare_init(local, e.ty, false, name);
        // Moved on one branch alone (`Intrinsic::AnyToExact`'s fallback takes the `any`).
        let i = local.0 as usize;
        let ty = self.info[i].ty;
        let flagged = self.init_flagged.get(i) == Some(&true);
        if flagged && self.info[i].droppable && self.cx.needs_drop(ty) {
            self.info[i].flag = Some(self.new_local(Ty::Bool, Some(format!("init.{i}.dropflag"))));
            self.info[i].zero_parts = true;
        }
    }

    /// A local a pattern binds in a global's initializer (`init_locals`: the `??`, `!` and
    /// optional chains there bind the payload), declared as [`Self::declare_init_local`]
    /// declares a `let`'s, when the pattern binds it: a binding by reference of an aggregate
    /// holds a pointer to the matched part, as in a function body (`declare_body_locals`).
    pub(super) fn declare_init_binding(
        &mut self,
        local: hir::LocalId,
        ty: hir::TyId,
        by_ref: bool,
    ) {
        self.declare_init(local, ty, by_ref, None);
    }

    fn declare_init(
        &mut self,
        local: hir::LocalId,
        ty: hir::TyId,
        by_ref: bool,
        name: Option<&str>,
    ) {
        let i = local.0 as usize;
        let ty = self.sub(ty);
        let (t, indirect) = match self.cx.ty(ty) {
            Ty::Agg(_) if by_ref => (Ty::Ptr, true),
            t => (t, false),
        };
        let name = name.map_or_else(|| format!("init.{i}"), str::to_string);
        let vir = (t != Ty::Unit).then(|| self.new_local(t, Some(name)));
        let droppable = vir.is_some() && !by_ref && self.cx.tracked(ty);
        let li = super::LInfo::new(vir, ty, indirect, droppable, super::LState::Uninit);
        if self.info.len() <= i {
            self.info.resize_with(i + 1, || {
                super::LInfo::new(None, ty, false, false, super::LState::Uninit)
            });
        }
        self.info[i] = li;
    }

    /// The module state block (a `Ptr`), to reach slot `slot` (the runtime stops with a
    /// `ReferenceError` when that slot's initializer has not run yet).
    fn module_block(&mut self, slot: u32) -> Operand {
        // The descriptor now, so that the initializers it names are built with the rest of the
        // program, before the access functions decide.
        self.cx.module_desc();
        let access = match self.cx.process_slot(slot) {
            true => Access::Process,
            false => Access::State,
        };
        let f = self.cx.func(Work::ModuleAccess(access));
        let p = self.temp(Ty::Ptr);
        let args = vec![cint(slot as i128, Ty::U64)];
        self.call(vir::Callee::Func(f), args, Some(Place::local(p)), false);
        Operand::Copy(Place::local(p))
    }

    /// [`Self::module_block`]'s function: the executor in Velt's hook or the runtime's entry.
    /// `process`: for a slot of a `workers.process` module, the block `main` uses also in a
    /// worker's isolate.
    fn state_through(&mut self, slot: Operand, process: bool) -> Operand {
        let desc = self.cx.module_desc();
        if self.cx.module_sched() && self.cx.isolates && !process {
            // A worker's own copy in its isolate (sched_isolate.velt), else the shared block.
            let (d, c) = (self.desc_arg(desc), self.module_copy_arg());
            let b = hooks::sched_module_state_iso(
                self,
                ty::USize::arg(d),
                ty::USize::arg(c),
                ty::U64::arg(slot),
            );
            let b = b.emit(self).op();
            return self.rvalue_temp(Ty::Ptr, Rvalue::Cast(b, Ty::Ptr));
        }
        if self.cx.module_sched() {
            // The executor in Velt's workers keep the module lock (sched_module.velt).
            let d = self.desc_arg(desc);
            let b = hooks::sched_module_state(self, ty::USize::arg(d), ty::U64::arg(slot));
            let b = b.emit(self).op();
            return self.rvalue_temp(Ty::Ptr, Rvalue::Cast(b, Ty::Ptr));
        }
        if self.module_hooks() {
            // A native program without the executor: module_blocks.velt (#2196 9c).
            let d = self.desc_arg(desc);
            let b = hooks::module_state(self, ty::USize::arg(d), ty::U64::arg(slot));
            let b = b.emit(self).op();
            return self.rvalue_temp(Ty::Ptr, Rvalue::Cast(b, Ty::Ptr));
        }
        let f = self
            .cx
            .extern_sym("velt_module_state", vec![Ty::Ptr, Ty::U64], Ty::Ptr, false);
        let p = self.temp(Ty::Ptr);
        self.call(
            vir::Callee::Extern(f),
            vec![Operand::Const(Const::Static(desc), Ty::Ptr), slot],
            Some(Place::local(p)),
            false,
        );
        Operand::Copy(Place::local(p))
    }

    /// The place of module state slot `slot` of the current task.
    pub(super) fn module_slot(&mut self, slot: u32) -> Place {
        let block = self.module_block(slot);
        self.slot_in(block, slot)
    }

    pub(super) fn slot_in(&mut self, block: Operand, slot: u32) -> Place {
        let ty = self.cx.module_state_ty();
        let ty = ty.unwrap_or_else(|| super::ice("module state slot without module state"));
        let vt = self.cx.ty(ty);
        let base = proj(&self.operand_place(block, Ty::Ptr), Proj::Deref(vt));
        self.field_place(&base, ty, slot)
    }

    /// The slot of global `d` when it is a module-level `let`.
    pub(super) fn slot_of(&self, d: hir::DefId) -> Option<u32> {
        crate::lower::record::answer("slot", d, || self.find_slot_of(d))
    }

    fn find_slot_of(&self, d: hir::DefId) -> Option<u32> {
        self.cx.slot_index.get(&d).copied()
    }

    /// Is the place `e` a module state slot (a module-level `let`, or a module `const` that is
    /// not a constant), or a place rooted in one?
    pub(super) fn rooted_in_slot(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            E::Global(d) => self.slot_of(*d).is_some(),
            E::Field { base, .. } | E::Index { base, .. } => self.rooted_in_slot(base),
            E::UnwrapSome(base, _) | E::UnwrapVariant { expr: base, .. } | E::Downcast(base) => {
                self.rooted_in_slot(base)
            }
            _ => false,
        }
    }

    /// Does any code assign global `d`'s slot as a whole (`d = v`, `d += v`, `d++`)? A slot
    /// nothing reassigns (a module `const`, or a `let` only changed in place) keeps its value
    /// while any call runs: only what lies inside it may be replaced.
    pub(super) fn slot_reassigned(&mut self, d: hir::DefId) -> bool {
        crate::lower::record::answer("slot_reassigned", d, || self.find_slot_reassigned(d))
    }

    fn find_slot_reassigned(&mut self, d: hir::DefId) -> bool {
        if self.slot_of(d).is_none() {
            return false;
        }
        let hir = self.cx.hir;
        self.cx
            .reassigned_slots
            .get_or_insert_with(|| reassigned_slots(hir))
            .contains(&d)
    }

    /// `(state: ptr)`: evaluate the initializers of slots `from..to` in order into their slots
    /// (the block is zeroed: nothing old to drop). An error an initializer throws ends the
    /// process (`Uncaught`). After the last slot every slot may be read (`u64::MAX`).
    pub(super) fn build_module_init(cx: &mut Cx<'_>, from: u32, to: u32) -> Function {
        let (all, deferred) = cx
            .hir
            .module_state()
            .map(|m| (m.slots.clone(), m.deferred))
            .unwrap_or_default();
        let len = all.len();
        let slots = all
            .get(from as usize..to as usize)
            .unwrap_or_default()
            .to_vec();
        let mut lw = FnLower::bare(cx, vec![]);
        lw.init_locals = Some(0);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        lw.push_scope(ScopeKind::Block);
        for (i, d) in (from as usize..).zip(slots) {
            match lw.cx.jit {
                // For `velt dev`, whose reloads run a changed one alone: a function each.
                true => {
                    let f = lw.cx.func(Work::ModuleSlot(i as u32));
                    let args = vec![Operand::Copy(Place::local(state))];
                    lw.call(vir::Callee::Func(f), args, None, false);
                }
                false => lw.init_slot(d, i as u32, state),
            }
            if !lw.dead() {
                // Slots up to this one may be read from now on.
                let n = cint(ready_count(i + 1, len), Ty::U64);
                let ready = lw.cx.func(Work::ModuleAccess(Access::Ready));
                let args = vec![Operand::Copy(Place::local(state)), n];
                lw.call(vir::Callee::Func(ready), args, None, false);
            }
        }
        lw.pop_scope();
        lw.terminate(Terminator::Return(super::unit()));
        // The state's own initializer, or a part of the root file's slots.
        let name = match (from, to) {
            (0, t) if t == deferred => "_Gmodule_init".to_string(),
            _ => format!("_Gmodule_init_{from}_{to}"),
        };
        lw.finish(name, vec![Ty::Ptr], Ty::Unit)
    }

    /// Evaluates the initializer of slot `i`, the global `d`, into its place in the block at `state`
    /// (what was there is not dropped). An error it throws ends the process (`Uncaught`), but in
    /// a reload's run of it ([`Self::exit_initializer`]).
    fn init_slot(&mut self, d: hir::DefId, i: u32, state: vir::Local) {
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
        if !self.dead() {
            let p = self.slot_in(Operand::Copy(Place::local(state)), i);
            match weak {
                Some(read) => self.weak_store(p, v, read),
                None => self.store(p, v),
            }
        }
        self.pop_scope();
        self.pop_scope();
    }

    /// `(state: ptr)`: [`Self::init_slot`] of slot `i` alone (`Work::ModuleSlot`).
    pub(super) fn build_module_slot(cx: &mut Cx<'_>, i: u32) -> Function {
        let slot = (cx.hir.module_state()).and_then(|m| m.slots.get(i as usize).copied());
        let d = slot.unwrap_or_else(|| super::ice("an initializer of no module state slot"));
        let mut lw = FnLower::bare(cx, vec![]);
        lw.init_locals = Some(0);
        lw.in_module_slot = true;
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        lw.push_scope(ScopeKind::Block);
        lw.init_slot(d, i, state);
        lw.pop_scope();
        lw.terminate(Terminator::Return(super::unit()));
        lw.finish(format!("{SLOT_INIT}{i}"), vec![Ty::Ptr], Ty::Unit)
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

    /// The address of module descriptor `desc`, as a hook's `usize` argument.
    fn desc_arg(&mut self, desc: StaticId) -> Operand {
        let p = Operand::Const(Const::Static(desc), Ty::Ptr);
        self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64))
    }

    /// The address of the module state's copy glue (`Work::ModuleCopy`), as a hook's `usize`
    /// argument: the isolates' hooks copy the block with it (sched_isolate.velt).
    fn module_copy_arg(&mut self) -> Operand {
        let f = self.cx.func(Work::ModuleCopy);
        let p = Operand::Const(Const::Func(f), Ty::Ptr);
        self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64))
    }

    /// The module state block, allocated and initialized on the first access, without the
    /// check that a slot is initialized (rt_abi.md "Module state").
    fn whole_block(&mut self) -> Operand {
        self.cx.module_desc();
        let f = self.cx.func(Work::ModuleAccess(Access::Block));
        let p = self.temp(Ty::Ptr);
        self.call(vir::Callee::Func(f), vec![], Some(Place::local(p)), false);
        Operand::Copy(Place::local(p))
    }

    /// [`Self::whole_block`]'s function: the executor in Velt's hook or the runtime's entry.
    fn block_through(&mut self) -> Operand {
        let desc = self.cx.module_desc();
        if self.cx.module_sched() && self.cx.isolates {
            let (d, c) = (self.desc_arg(desc), self.module_copy_arg());
            let b = hooks::sched_module_block_iso(self, ty::USize::arg(d), ty::USize::arg(c));
            let b = b.emit(self).op();
            return self.rvalue_temp(Ty::Ptr, Rvalue::Cast(b, Ty::Ptr));
        }
        if self.cx.module_sched() {
            let d = self.desc_arg(desc);
            let b = hooks::sched_module_block(self, ty::USize::arg(d))
                .emit(self)
                .op();
            return self.rvalue_temp(Ty::Ptr, Rvalue::Cast(b, Ty::Ptr));
        }
        if self.module_hooks() {
            let d = self.desc_arg(desc);
            let b = hooks::module_block(self, ty::USize::arg(d)).emit(self).op();
            return self.rvalue_temp(Ty::Ptr, Rvalue::Cast(b, Ty::Ptr));
        }
        let f = self
            .cx
            .extern_sym("velt_module_block", vec![Ty::Ptr], Ty::Ptr, false);
        let p = self.temp(Ty::Ptr);
        let args = vec![Operand::Const(Const::Static(desc), Ty::Ptr)];
        self.call(vir::Callee::Extern(f), args, Some(Place::local(p)), false);
        Operand::Copy(Place::local(p))
    }

    /// Initialize the module state before `main` runs, as Node evaluates the modules first
    /// (the root file's slots excepted: its `main` initializes them, `init_slots`).
    pub(super) fn init_module_state(&mut self) {
        if self.cx.hir.module_state().is_some() {
            self.whole_block();
        }
    }

    /// `Intrinsic::InitSlots(from, to)`: the root file's slots `from..to`, where the root
    /// file's statements reach their declarations.
    pub(super) fn init_slots(&mut self, from: u32, to: u32) {
        let block = self.whole_block();
        let f = self.cx.func(Work::ModuleInit(from, to));
        self.call(vir::Callee::Func(f), vec![block], None, false);
    }
}

/// The `ready` count after slot `n - 1` of `len` is stored: `u64::MAX` after the last one (the
/// whole block may be dropped at exit).
fn ready_count(n: usize, len: usize) -> i128 {
    match n == len {
        true => u64::MAX as i128,
        false => n as i128,
    }
}

/// The globals some function body or global initializer assigns as a whole (one walk over the
/// program, only for a program with module state).
pub(super) fn reassigned_slots(hir: Whole<'_>) -> FxHashSet<hir::DefId> {
    let mut out = FxHashSet::default();
    if hir.module_state().is_none() {
        return out;
    }
    walk_writes(hir, &mut |_, e| {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            if let E::Global(d) = place.kind {
                out.insert(d);
            }
        }
    });
    out
}

/// Call `f` with every expression of every function body and global initializer that may
/// write a place (an assignment, a compound assignment, a call, an `await`), and the definition it is in
/// (each closure's body is a function of its own, walked with the others).
pub(super) fn walk_writes(hir: Whole<'_>, f: &mut dyn FnMut(hir::DefId, &hir::Expr)) {
    for (i, def) in hir.all_defs().iter().enumerate() {
        let d = hir::DefId(i as u32);
        let mut g = |e: &hir::Expr| f(d, e);
        match def {
            hir::Def::Fn(fd) => block(&fd.body.block, &mut g),
            hir::Def::Global(gd) => expr(&gd.init, &mut g),
            _ => {}
        }
    }
}

/// Every expression of block `b` (not those of the closures it makes, whose bodies are defs of
/// their own), each before its parts.
pub(super) fn walk_block_all(b: &hir::Block, f: &mut dyn FnMut(&hir::Expr)) {
    let mut each = |e: &hir::Expr| all(e, f);
    stmts_of(b, &mut each);
}

/// [`walk_block_all`] over one expression.
pub(super) fn walk_expr_all(e: &hir::Expr, f: &mut dyn FnMut(&hir::Expr)) {
    all(e, f);
}

fn all(e: &hir::Expr, f: &mut dyn FnMut(&hir::Expr)) {
    f(e);
    if let E::Block(b) = &e.kind {
        return walk_block_all(b, f);
    }
    super::frame_envs::children(e, &mut |x| all(x, f));
}

/// The top-level expressions of block `b`'s statements (and of the blocks they hold), in order.
fn stmts_of(b: &hir::Block, f: &mut dyn FnMut(&hir::Expr)) {
    for s in &b.stmts {
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(&mut *f),
            S::LetPat { init, .. } | S::Expr(init) | S::Return(Some(init)) => f(init),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                f(cond);
                stmts_of(then, f);
                els.iter().for_each(|b| stmts_of(b, f));
            }
            S::While {
                cond, body, step, ..
            } => {
                f(cond);
                stmts_of(body, f);
                step.iter().for_each(&mut *f);
            }
            S::ForOf { iter, body, .. } => {
                f(iter);
                stmts_of(body, f);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                stmts_of(body, f);
                catch.iter().for_each(|(_, b)| stmts_of(b, f));
                finally.iter().for_each(|b| stmts_of(b, f));
            }
            S::Block(b) => stmts_of(b, f),
        }
    }
    b.value.iter().for_each(|e| f(e));
}

/// [`walk_writes`] over one expression.
pub(super) fn walk_expr_writes(e: &hir::Expr, f: &mut dyn FnMut(&hir::Expr)) {
    expr(e, f);
}

fn block(b: &hir::Block, f: &mut dyn FnMut(&hir::Expr)) {
    for s in &b.stmts {
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| expr(e, f)),
            S::LetPat { init, .. } | S::Expr(init) | S::Return(Some(init)) => expr(init, f),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                expr(cond, f);
                block(then, f);
                els.iter().for_each(|b| block(b, f));
            }
            S::While {
                cond, body, step, ..
            } => {
                expr(cond, f);
                block(body, f);
                step.iter().for_each(|e| expr(e, f));
            }
            S::ForOf { iter, body, .. } => {
                expr(iter, f);
                block(body, f);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                block(body, f);
                catch.iter().for_each(|(_, b)| block(b, f));
                finally.iter().for_each(|b| block(b, f));
            }
            S::Block(b) => block(b, f),
        }
    }
    b.value.iter().for_each(|e| expr(e, f));
}

fn expr(e: &hir::Expr, f: &mut dyn FnMut(&hir::Expr)) {
    match &e.kind {
        E::Assign { .. }
        | E::CompoundAssign { .. }
        | E::Call { .. }
        | E::Await(_)
        | E::New { .. } => f(e),
        E::Block(b) => return block(b, f),
        _ => {}
    }
    super::frame_envs::children(e, &mut |x| expr(x, f));
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The function of module state access `a` (`Work::ModuleAccess`), built once every other
    /// function but the static atomics' release is: the executor in Velt's hook when the program
    /// runs on it, else the runtime's entry.
    pub(super) fn build_module_access(cx: &'c mut Cx<'h>, a: Access) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        lw.push_scope(ScopeKind::Block);
        let (name, params, ret) = match a {
            Access::State | Access::Process => {
                let slot = lw.new_local(Ty::U64, Some("slot".into()));
                let process = a == Access::Process;
                let b = lw.state_through(Operand::Copy(Place::local(slot)), process);
                lw.terminate(Terminator::Return(b));
                let name = match process {
                    true => "_Gmodule_state_process",
                    false => "_Gmodule_state",
                };
                (name, vec![Ty::U64], Ty::Ptr)
            }
            Access::Block => {
                let b = lw.block_through();
                lw.terminate(Terminator::Return(b));
                ("_Gmodule_block", vec![], Ty::Ptr)
            }
            Access::Ready => {
                let state = lw.new_local(Ty::Ptr, Some("state".into()));
                let n = lw.new_local(Ty::U64, Some("n".into()));
                let (st, n) = (
                    Operand::Copy(Place::local(state)),
                    Operand::Copy(Place::local(n)),
                );
                lw.ready_through(st, n);
                lw.terminate(Terminator::Return(super::unit()));
                ("_Gmodule_ready", vec![Ty::Ptr, Ty::U64], Ty::Unit)
            }
            Access::Touch | Access::With | Access::WithEnd => lw.module_lock_body(a),
        };
        lw.scopes.clear();
        lw.finish(name.into(), params, ret)
    }

    /// Slots up to `n` of the block at `state` may be read from now on.
    fn ready_through(&mut self, state: Operand, n: Operand) {
        if self.cx.module_sched() {
            let st = self.rvalue_temp(Ty::U64, Rvalue::Cast(state, Ty::U64));
            hooks::sched_module_ready(self, ty::USize::arg(st), ty::U64::arg(n)).emit(self);
            return;
        }
        if self.module_hooks() {
            let st = self.rvalue_temp(Ty::U64, Rvalue::Cast(state, Ty::U64));
            hooks::module_ready(self, ty::USize::arg(st), ty::U64::arg(n)).emit(self);
            return;
        }
        let ready =
            self.cx
                .extern_sym("velt_module_ready", vec![Ty::Ptr, Ty::U64], Ty::Unit, false);
        self.call(vir::Callee::Extern(ready), vec![state, n], None, false);
    }
}
