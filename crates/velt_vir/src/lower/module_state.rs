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

use velt_sema::hir::{self, ExprKind as E, StmtKind as S};

mod fixed;
mod lasting;
mod more_slots;
mod reassigned;
mod unread;
pub(super) use lasting::MayLast;
pub(super) use more_slots::slot_index;
pub(super) use reassigned::Reassigned;
pub(super) use unread::Unread;

use super::cint;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::record::{self, Say as _};
use super::whole::Whole;
use super::{Cx, FnLower, ScopeKind, Work};
use crate::lower::record::Overview;
use crate::vir::{
    self, Const, Function, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator, Ty,
};

/// An access of module state, one function each (`Work::ModuleAccess`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Access {
    /// `(slot: u64) -> ptr`: the block, to reach slot `slot` (checked to be initialized).
    State,
    /// `State` for a slot of a `workers.process` module (#5224): in a program with isolates the
    /// block `main` uses, under the module lock, also from a worker's isolate.
    Process,
    /// `State` for a slot nothing changes once it is initialized (module_state/fixed.rs): without the
    /// module lock then.
    Fixed,
    /// `() -> bool`: whether functions in module state are made to last (module_state/lasting.rs).
    Lasting,
    /// `(env: ptr) -> bool`: asks a function's environment to last; whether it does.
    AskToLast,
    /// `(env: ptr, drop: ptr)`: environment `env` lasts from now on, if `drop` is its drop entry.
    Last,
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

/// Slots of the module state that one function initializes (`Work::ModuleInit`), which a version of
/// `velt dev` after this one has too, with others before or between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Slots {
    /// Those before the root file's: the state's own initializer.
    Own,
    /// The ones from the first to the second of these, in initialization order: of the root file, which
    /// its `main` initializes.
    Root(u32, u32),
}

impl Work {
    /// Is it a module state access's function, in any of the lock modes (`Cx::func_in`)?
    fn module_access(&self) -> bool {
        match self {
            Work::ModuleAccess(_) => true,
            Work::Checked(w)
            | Work::Read(w)
            | Work::ReadOwn(w)
            | Work::ByMode(w)
            | Work::Deferred(w) => w.module_access(),
            _ => false,
        }
    }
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
                if let (true, Some(held)) = (work.module_access(), &mut self.held) {
                    held.push((fid, work));
                    continue;
                }
                if self.unread.holds(fid, &work) {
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
                if self.holds_trace(fid, &work) {
                    continue;
                }
                self.build_now(fid, &work);
            }
            if self.settle_slots() {
                continue;
            }
            match (main, self.held.take()) {
                (true, Some(held)) => {
                    if self.module_sched() {
                        self.seed_sched_exports();
                    }
                    self.queue.extend(held);
                }
                (true, None) if self.statics_drop() => {}
                (true, None) if self.traces_wait() && !self.traces.last => return,
                (true, None) if self.traces_wait() => self.start_traces(),
                (true, None) => {
                    // Every function is built: every descriptor a release site needed is made. The
                    // table names trace glue that no function asked for (of what a class refers to
                    // that nothing constructs), and that glue may ask for more.
                    self.cycle_table_fill();
                    if self.queue.is_empty() {
                        return;
                    }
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
    /// written type of the same shape are one type there (#4728). A last element without a size,
    /// that no value has, tells it from a tuple type of the program with the same elements, which
    /// may be a counted object or have a view's word (#7028).
    pub(super) fn module_state_ty(&mut self) -> Option<hir::TyId> {
        let ty = self.hir.module_state()?.ty;
        Some(self.state_ty_of(ty))
    }

    /// [`Self::module_state_ty`] of the module state with the slots' types `ty`.
    fn state_ty_of(&mut self, ty: hir::TyId) -> hir::TyId {
        let ty = self.canon(ty);
        let hir::TyKind::Tuple(mut slots) = self.kind(ty) else {
            super::ice("module state is not a tuple")
        };
        slots.push(self.intern(hir::TyKind::Never));
        self.intern(hir::TyKind::Tuple(slots))
    }

    /// The descriptor `{ size, align, init, drop, names, rest, refresh }` of the program's module
    /// state, and for `velt dev` `keys`.
    pub(super) fn module_desc(&mut self) -> StaticId {
        record::named("module", || ().say());
        if let Some(d) = self.module_desc {
            return d;
        }
        let _apart = record::apart();
        let ms = self
            .hir
            .module_state()
            .unwrap_or_else(|| super::ice("module state slot without module state"));
        let order = ms.in_order();
        let slots: Vec<hir::DefId> = order.iter().map(|&i| ms.slots[i as usize]).collect();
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
        let (deferred, len) = (ms.deferred, order.len() as u32);
        let init = self.func(Work::ModuleInit(Slots::Own));
        let drop = self.module_drop_func();
        let names = self.static_bytes(names, 1);
        let mut bytes = vec![0u8; if self.jit { 64 } else { 56 }];
        let size = self.with_room(size.into());
        bytes[0..8].copy_from_slice(&size.to_le_bytes());
        bytes[8..16].copy_from_slice(&(align as u64).to_le_bytes());
        let mut relocs = vec![
            (16, Const::Func(init)),
            (24, Const::Func(drop)),
            (32, Const::Static(names)),
        ];
        // The root file's slots, for a block made for code swapped in (`velt dev`), whose
        // `main` does not run again: null when `init` does them all.
        if let Some(root) = self.root_slots(deferred, len) {
            relocs.push((40, Const::Func(self.func(Work::ModuleInit(root)))));
        }
        // Where `velt dev` says which initializers a version runs again over the block of the one
        // before (velt_codegen_cl `dev/refresh.rs`); null in any other program.
        if self.jit {
            relocs.push((48, Const::Static(self.refresh_word())));
            // The key of each of the names.
            let keys = order
                .iter()
                .flat_map(|&i| u64::from(self.state_key(i)).to_le_bytes());
            let keys = keys.collect();
            relocs.push((56, Const::Static(self.static_bytes(keys, 8))));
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
        let lent = self.init_lent.remove(&local);
        let droppable = vir.is_some() && !by_ref && !lent && self.cx.tracked(ty);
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
        self.cx.note_slot(slot);
        let access = match self.cx.process_slot(slot) {
            true => Access::Process,
            false if self.fixed_by_type(slot) => Access::Fixed,
            false => Access::State,
        };
        let f = self.cx.func(Work::ModuleAccess(access));
        let p = self.temp(Ty::Ptr);
        let args = vec![cint(i128::from(self.cx.state_key(slot)), Ty::U64)];
        self.call(vir::Callee::Func(f), args, Some(Place::local(p)), false);
        Operand::Copy(Place::local(p))
    }

    /// [`Self::module_block`]'s function: the executor in Velt's hook or the runtime's entry.
    /// `process`: for a slot of a `workers.process` module, the block `main` uses also in a
    /// worker's isolate.
    pub(super) fn state_through(&mut self, slot: Operand, process: bool) -> Operand {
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
        if let Some(functions) = self.cx.may_last(slot) {
            return self.lasting_slot(slot, &functions);
        }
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
        if !matches!(self.cx.hir.def(d), hir::Def::Global(g) if g.is_slot) {
            return None;
        }
        crate::lower::record::answer("slot", d, |_| self.find_slot_of(d))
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
            E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => self.rooted_in_slot(base),
            _ => false,
        }
    }

    /// Does any code assign global `d`'s slot as a whole (`d = v`, `d += v`, `d++`)? A slot
    /// nothing reassigns (a module `const`, or a `let` only changed in place) keeps its value
    /// while any call runs: only what lies inside it may be replaced.
    pub(super) fn slot_reassigned(&mut self, d: hir::DefId) -> bool {
        crate::lower::record::answer("slot_reassigned", d, |_| self.find_slot_reassigned(d))
    }

    fn find_slot_reassigned(&mut self, d: hir::DefId) -> bool {
        if self.slot_of(d).is_none() {
            return false;
        }
        self.cx.reassigned().contains(&d)
    }

    /// `(state: ptr)`: evaluate the initializers of these slots in order into their slots
    /// (the block is zeroed: nothing old to drop). An error an initializer throws ends the
    /// process (`Uncaught`). After the last slot every slot may be read (`u64::MAX`).
    pub(super) fn build_module_init(cx: &mut Cx<'_>, which: Slots) -> Function {
        let state = cx.hir.module_state();
        let order = state.map_or(vec![], |m| m.in_order());
        let at = |slot: u32| {
            let at = order.iter().position(|&i| i == slot);
            at.unwrap_or_else(|| super::ice("the initializer of a slot that is gone"))
        };
        // The state's own initializer, or a part of the root file's slots.
        let (of, name) = match which {
            Slots::Own => {
                let to = state.map_or(0, |m| m.deferred as usize);
                (0..to, "_Gmodule_init".to_string())
            }
            Slots::Root(first, last) => {
                let (from, to) = (cx.state_key(first), cx.state_key(last) + 1);
                (
                    at(first)..at(last) + 1,
                    format!("_Gmodule_init_{from}_{to}"),
                )
            }
        };
        let len = order.len();
        let mut lw = FnLower::bare(cx, vec![]);
        lw.init_locals = Some(0);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        lw.push_scope(ScopeKind::Block);
        for n in of {
            let i = order[n];
            // Nothing reads it: only the last one's end counts, after which the block is whole.
            let left_out = lw.cx.left_out(i);
            if left_out && n + 1 < len && !lw.cx.jit {
                continue;
            }
            match lw.cx.jit {
                _ if left_out && !lw.cx.jit => {}
                // For `velt dev`, whose reloads run a changed one alone: a function each, which does
                // nothing for one left out.
                true => {
                    let f = lw.cx.func(Work::ModuleSlot(i));
                    let args = vec![Operand::Copy(Place::local(state))];
                    lw.call(vir::Callee::Func(f), args, None, false);
                }
                false => {
                    let slot = lw.cx.hir.module_state().map(|m| m.slots[i as usize]);
                    let d = slot.unwrap_or_else(|| super::ice("a slot without module state"));
                    if let Some(at) = lw.init_slot(d, i, state) {
                        lw.make_last(i, &at);
                    }
                }
            }
            if !lw.dead() {
                // Slots up to this one may be read from now on.
                let ready = match n + 1 == len {
                    // The whole block may be dropped at exit.
                    true => i128::from(u64::MAX),
                    false => i128::from(lw.cx.state_key(i)) + 1,
                };
                lw.slots_ready(state, ready);
            }
        }
        lw.pop_scope();
        lw.terminate(Terminator::Return(super::unit()));
        lw.finish(name, vec![Ty::Ptr], Ty::Unit)
    }

    /// The slots with a key below `n` of the block at `state` may be read from now on, and no other.
    pub(super) fn slots_ready(&mut self, state: vir::Local, n: i128) {
        let ready = self.cx.func(Work::ModuleAccess(Access::Ready));
        let args = vec![Operand::Copy(Place::local(state)), cint(n, Ty::U64)];
        self.call(vir::Callee::Func(ready), args, None, false);
    }

    /// The address of module descriptor `desc`, as a hook's `usize` argument.
    pub(super) fn desc_arg(&mut self, desc: StaticId) -> Operand {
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
        if self.cx.module_state_needed() {
            self.whole_block();
        }
    }

    /// `Intrinsic::InitSlots(from, to)`: the root file's slots `from..to`, where the root
    /// file's statements reach their declarations.
    pub(super) fn init_slots(&mut self, from: u32, to: u32) {
        let block = self.whole_block();
        let slots = (self.cx.root_slots(from, to))
            .unwrap_or_else(|| super::ice("the initializers of no slot"));
        let f = self.cx.func(Work::ModuleInit(slots));
        self.call(vir::Callee::Func(f), vec![block], None, false);
    }
}

/// Call `f` with every expression of the code of definition `d` (a function's body, a global's initializer)
/// that may write a place (an assignment, a compound assignment, a call, an `await`); each closure's body is a
/// function of its own.
pub(super) fn walk_writes_of(
    (hir, o): (Whole<'_>, Overview<'_>),
    d: hir::DefId,
    f: &mut dyn FnMut(&hir::Expr),
) {
    match &hir.all_defs(o)[d.0 as usize] {
        hir::Def::Fn(fd) => block(&fd.body.block, f),
        hir::Def::Global(gd) => expr(&gd.init, f),
        _ => {}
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
            S::LetPat { init, .. } => f(init),
            S::Expr(init) | S::Return(Some(init)) => f(init),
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
                step.iter().for_each(|e| f(e));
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

/// [`walk_writes_of`] over one expression.
pub(super) fn walk_expr_writes(e: &hir::Expr, f: &mut dyn FnMut(&hir::Expr)) {
    expr(e, f);
}

fn block(b: &hir::Block, f: &mut dyn FnMut(&hir::Expr)) {
    for s in &b.stmts {
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| expr(e, f)),
            S::LetPat { init, .. } => expr(init, f),
            S::Expr(init) | S::Return(Some(init)) => expr(init, f),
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
                let name = super::MODULE_ACCESS[usize::from(process)];
                (name, vec![Ty::U64], Ty::Ptr)
            }
            Access::Block => {
                let b = lw.block_through();
                lw.terminate(Terminator::Return(b));
                (super::MODULE_ACCESS[2], vec![], Ty::Ptr)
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
            Access::Fixed => lw.fixed_access_body(),
            Access::Lasting => lw.lasting_access_body(),
            Access::AskToLast => lw.ask_to_last_body(),
            Access::Last => lw.last_body(),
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
