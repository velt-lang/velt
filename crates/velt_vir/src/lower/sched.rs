//! The executor in Velt (std/lang/hooks/sched.velt, #2649), which runs every program's tasks,
//! natively and on WebAssembly (#3905). Lowering calls its hooks for `velt_main`'s root, a spawn
//! from an initial state or of a heap future, the pin of the next spawn to a worker,
//! `await yieldNow()` and a stored `yieldNow()`, boxed and started promises, what `console.log`
//! peeks at, the hand-over of a promise to another task, the microtask step of `await`, the
//! prelude's microtasks (`velt_sched_microtask`), the process lifetime (keep-alive references, a
//! due `unref()`'d timer's question), `sleep` and the prelude's Node timer order
//! (`velt_sched_timer_new`, `_turn`, `_again`, `_clear`, `_free`), and at the end of `velt_main`
//! the tasks still alive. A pinned spawn (`spawn(p, { worker })`) is a task of the executor's
//! worker it names.

use super::cint;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::job::Job;
use super::FnLower;
use crate::vir::{Const, Operand, Place, Rvalue, Ty};

/// The externs std declares whose jobs the executor in Velt does (velt_common).
pub(super) use velt_common::std_hooks::SCHED_EXTERNS as EXTERNS;
/// The prelude's question of a due `unref()`'d timer.
pub(super) use velt_common::std_hooks::SCHED_UNREF_DUE as UNREF_DUE;

impl FnLower<'_, '_> {
    /// Are cells checked (the executor in Velt's table, sched_cells.velt)? Only where it runs the
    /// program and sema loaded the table or declared its hooks from the executor's object: a
    /// program without tasks doesn't load the executor (velt_sema `lazy_std` `sched_hooks`,
    /// #2649 P3(a)), and with no task to tell apart it has nothing to check.
    pub(super) fn std_cells(&self) -> bool {
        let name = velt_common::std_hook!(sched_cell_new);
        self.cx.std_hook_if_loaded(name).is_some() || self.cx.std_hook_callable(name)
    }

    /// Did sema check the executor's hook `name` (the program runs something on the executor)?
    /// A program that runs nothing on it neither loads nor checks its hooks (#2880).
    /// `velt_main`'s first step under the executor in Velt: this thread is the program's
    /// (program_thread.velt, #3085), the only one the executor's worker 0 starts on. Nothing for a
    /// program that runs nothing on the executor.
    pub(super) fn mark_program_thread(&mut self) {
        if self.sched_hook_live(velt_common::std_hook!(program_thread)) {
            hooks::program_thread(self).emit(self);
            // A function C calls may share a promise on a C library's own thread, where no task
            // is: the executor's share goes to the off-task hub there (share_off.velt, #2196 J),
            // which sema loads only for a program with such a function of its own.
            if self.sched_hook_live(velt_common::std_hook!(share_off_arm)) {
                hooks::share_off_arm(self).emit(self);
            }
        }
    }

    /// The start (`enter`) or end of an exported function's call from C (c_export.rs): the tasks
    /// a C library's thread starts during the call wait for its end (sched_foreign.velt). Nothing
    /// for a program that runs nothing on the executor.
    pub(super) fn sched_export_call(&mut self, enter: bool) {
        let hook = if enter {
            velt_common::std_hook!(sched_export_enter)
        } else {
            velt_common::std_hook!(sched_export_exit)
        };
        if !self.sched_hook_live(hook) {
            return;
        }
        if enter {
            hooks::sched_export_enter(self).emit(self);
        } else {
            hooks::sched_export_exit(self).emit(self);
            // A foreign loop's handler on the first thread: what it made ready wakes the loop
            // (entry_foreign.rs).
            self.foreign_called_back();
        }
    }

    /// std's `cpuStart` (std/lang/hooks/cpu.velt): the CPU's feature word and the start-up check
    /// of the build's requirement, `velt_main`'s step before any other Velt code.
    pub(super) fn cpu_start(&mut self) {
        if self.sched_hook_live(velt_common::std_hook!(cpu_start)) {
            hooks::cpu_start(self).emit(self);
        }
    }

    fn sched_hook_live(&self, name: &str) -> bool {
        self.cx.std_hook_callable(name)
    }

    /// Does module state go to module_blocks.velt's hooks: a native program that sema found with
    /// module state (velt_sema `lazy_std` `module_hooks`, #2196 9c) and without the executor (which
    /// has its own, `module_sched`)? Else the runtime's entries (a wasm target's).
    pub(super) fn module_hooks(&self) -> bool {
        !self.cx.module_sched() && self.module_hook_live(velt_common::std_hook!(module_state))
    }

    /// Can lowering call module_blocks.velt's hook `name`: sema declared the hooks in the
    /// module's object (prebuilt, the module not loaded; all of them or none), or checked it?
    pub(super) fn module_hook_live(&self, name: &str) -> bool {
        crate::lower::record::answer("module_hook", name, |_| self.find_module_hook_live(name))
    }

    fn find_module_hook_live(&self, name: &str) -> bool {
        let declared = *self.cx.module_hooks_declared.get_or_init(|| {
            let index = velt_common::std_hooks::hook_index::module_state;
            let hook = &velt_common::std_hooks::HOOKS[index];
            self.cx.hook_declared(hook).is_some()
        });
        declared || self.sched_hook_live(name)
    }

    /// Does a synchronous `main` that starts no tasks end with module_blocks.velt's `moduleExit`
    /// (the blocks go at a counted normal end)? Whenever sema loaded it (a native program with
    /// module state): its blocks are module_blocks.velt's whether they were reached through its
    /// own hooks or the executor's (sched_module.velt), and without tasks no `schedFinish` drops
    /// them.
    pub(super) fn module_exit_live(&self) -> bool {
        self.module_hook_live(velt_common::std_hook!(module_exit))
    }

    /// The exit with 1 after an uncaught error's report: under the executor in Velt its hook
    /// (`sched_exit`: the executor gives back the blocks it holds for the leak counters first),
    /// else std's `endProcess`. A program sema found running nothing on the executor has no
    /// executor blocks to give back, and its hooks are neither loaded nor checked (velt_sema
    /// `lazy_std` `sched_hooks`, #2880): it calls `endProcess` too, in either std mode.
    pub(super) fn exit_uncaught(&mut self) {
        if !self.sched_hook_live(velt_common::std_hook!(sched_exit)) {
            return self.exit_process(cint(1, Ty::I32));
        }
        if self.dead() {
            return;
        }
        hooks::sched_exit(self, ty::I32::arg(cint(1, Ty::I32))).emit(self);
        self.terminate(crate::vir::Terminator::Unreachable);
    }

    /// `schedUncaughtFirst()` (sched_node_report.velt): before a spawned task's root reports its uncaught
    /// error, the rejections that wait for a turn's end, which came first, are reported first
    /// (#4271). Nothing where the executor in Velt isn't loaded.
    pub(super) fn uncaught_first(&mut self) {
        if !self.sched_hook_live(velt_common::std_hook!(sched_uncaught_first)) {
            return;
        }
        if self.dead() {
            return;
        }
        hooks::sched_uncaught_first(self).emit(self);
    }

    /// `schedQuiet()` (sched_node_report.velt): whether the unclaimed rejection being dropped goes
    /// quietly, as a `bool` temporary; `None` where the executor in Velt isn't loaded.
    pub(super) fn sched_quiet(&mut self) -> Option<Operand> {
        if !self.sched_hook_live(velt_common::std_hook!(sched_quiet)) {
            return None;
        }
        let q = hooks::sched_quiet(self).emit(self).op();
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Use(q)))
    }

    /// Does the share of a promise go to the executor's hub (sched_share.velt, #2854)? Only where
    /// the executor is loaded: a program that runs nothing on it has none of its nodes, and every
    /// promise it shares goes to the off-task hub (share_off.velt).
    pub(super) fn sched_share_live(&self) -> bool {
        self.sched_hook_live(velt_common::std_hook!(sched_share))
    }

    /// The off-task hub's hooks are live where lowering calls them: sema loads them for every
    /// program with a promise in live code (velt_sema `lazy_std` `share_off_hooks`).
    fn share_off_live(&self) {
        if !self.sched_hook_live(velt_common::std_hook!(share_off)) {
            super::ice("a promise is shared, but sema loaded no off-task hub (share_off.velt)");
        }
    }

    /// `op` (a pointer or an integer) as a `usize` argument.
    pub(super) fn as_usize(&mut self, op: Operand) -> Operand {
        self.rvalue_temp(Ty::U64, Rvalue::Cast(op, Ty::U64))
    }

    /// `velt_main`'s root task `poll` with its state at `state`, run to completion. The third
    /// argument is 1 when tasks must stay on their worker: a program that may give a declared
    /// function properties through `any`, placed as when the runtime's module lock guarded them
    /// and worker 0 kept it (the lock is std's now, sched_module.velt; #2196 9c).
    pub(super) fn sched_block_on(&mut self, poll: Operand, state: Operand) {
        let (poll, state) = (self.as_usize(poll), self.as_usize(state));
        let stay = cint(i128::from(self.cx.boxing.fn_props.get()), Ty::U64);
        let (poll, state, stay) = (
            ty::USize::arg(poll),
            ty::USize::arg(state),
            ty::U64::arg(stay),
        );
        hooks::sched_block_on(self, poll, state, stay).emit(self);
    }

    /// `spawn(f(...))` from an initial state: seven arguments, then the result's transfer glue
    /// when it has one (an eighth argument, else null; the task may finish on another worker than
    /// its joiner's, with promises it started still using the result's objects there); its join
    /// handle, of promise type `ty`, owned by this expression like a job's (`job_value`): a
    /// use moves it and an unused one is dropped, where a plain temporary would be shared at its
    /// use and never dropped itself. `rejects`: the task's result is a `Result`, whose error keeps
    /// where it was thrown for the join, as a started promise's (`schedStart` with `rejecting`).
    pub(super) fn sched_spawn(
        &mut self,
        args: Vec<Operand>,
        rejects: bool,
        ty: velt_sema::hir::TyId,
    ) -> Operand {
        self.cx.sched_does(TASKS);
        let mut args = args;
        if args.len() == 7 {
            args.push(cint(0, Ty::Ptr));
        }
        let [poll, drop, state, size, align, rsize, rdrop, transfer] =
            <[Operand; 8]>::try_from(args.into_iter().take(8).collect::<Vec<_>>())
                .unwrap_or_else(|_| super::ice("a spawn takes seven or eight arguments"));
        let [poll, drop, state, rdrop, transfer] =
            [poll, drop, state, rdrop, transfer].map(|o| self.as_usize(o));
        let h = hooks::sched_spawn(
            self,
            ty::USize::arg(poll),
            ty::USize::arg(drop),
            ty::USize::arg(state),
            ty::U64::arg(size),
            ty::U64::arg(align),
            ty::U64::arg(rsize),
            ty::USize::arg(rdrop),
            ty::USize::arg(transfer),
            ty::Bool::arg(Operand::Const(Const::Bool(rejects), Ty::Bool)),
        )
        .emit(self)
        .op();
        let d = self.temp(Ty::Ptr);
        self.assign(Place::local(d), Rvalue::Cast(h, Ty::Ptr));
        let ty = self.sub(ty);
        self.owned_result(Some(d), ty)
    }

    /// `spawn(p)` of a heap future `fut` (`schedSpawnFut`'s arguments): a task on this
    /// thread polling it; its join handle, of promise type `ty`. `rejects`: as
    /// [`FnLower::sched_spawn`]'s.
    pub(super) fn sched_spawn_fut(
        &mut self,
        fut: Operand,
        rsize: Operand,
        rdrop: Operand,
        rejects: bool,
        ty: velt_sema::hir::TyId,
    ) -> Operand {
        self.cx.sched_does(TASKS);
        let [fut, rdrop] = [fut, rdrop].map(|o| self.as_usize(o));
        let h = hooks::sched_spawn_fut(
            self,
            ty::USize::arg(fut),
            ty::U64::arg(rsize),
            ty::USize::arg(rdrop),
            ty::Bool::arg(Operand::Const(Const::Bool(rejects), Ty::Bool)),
        )
        .emit(self)
        .op();
        let d = self.temp(Ty::Ptr);
        self.assign(Place::local(d), Rvalue::Cast(h, Ty::Ptr));
        let ty = self.sub(ty);
        self.owned_result(Some(d), ty)
    }

    /// `await yieldNow()`'s call before it suspends: its record on the task's yield list (a
    /// `usize`, 0 for none), its token: the suspension holds it until a resume or its cancel
    /// takes it (#3687).
    pub(super) fn sched_yield(&mut self, cx: Operand) -> Operand {
        let cx = self.as_usize(cx);
        hooks::sched_yield(self, ty::USize::arg(cx)).emit(self).op()
    }

    /// `await yieldNow()`'s question when it resumes: 1 (a `u32`) to go on, which frees its
    /// record, 0 to stay suspended (#3241); `record` is what `sched_yield` gave.
    pub(super) fn sched_yield_ready(&mut self, cx: Operand, record: Operand) -> Operand {
        let cx = self.as_usize(cx);
        hooks::sched_yield_ready(self, ty::USize::arg(cx), ty::USize::arg(record))
            .emit(self)
            .op()
    }

    /// The cancel of a state suspended at `await yieldNow()`: its record goes (0: nothing).
    pub(super) fn sched_yield_drop(&mut self, record: Operand) {
        hooks::sched_yield_drop(self, ty::USize::arg(record)).emit(self);
    }

    /// The end of `velt_main` with exit code `code`: when it is 0, the tasks still alive run to
    /// completion.
    pub(super) fn sched_finish(&mut self, code: &Operand) {
        // A JS host's turns end the program themselves (sched_host.velt).
        if !super::host::js_host(&self.cx.target) {
            let code = self.rvalue_temp(Ty::I32, Rvalue::Use(code.clone()));
            // It drops module state, which the disposes of cyclic garbage may read.
            self.cycles_exit();
            hooks::sched_finish(self, ty::I32::arg(code)).emit(self);
        }
    }

    /// The share of a promise (another holder of promise `f`, into `out`): the executor in
    /// Velt's hub (sched_share.velt, #2854), or in a program that runs nothing on the executor the
    /// off-task hub (share_off.velt, #2196 J), with the result's size, `share` (a `SharePoll` glue
    /// or null) and `drop` (its drop glue or null).
    pub(super) fn sched_share(
        &mut self,
        f: Operand,
        size: u64,
        share: Operand,
        drop: Operand,
        out: crate::vir::Local,
    ) -> Operand {
        let (f, share, drop) = (self.as_usize(f), self.as_usize(share), self.as_usize(drop));
        let size = cint(size as i128, Ty::U64);
        let (f, size) = (ty::USize::arg(f), ty::U64::arg(size));
        let (share, drop) = (ty::USize::arg(share), ty::USize::arg(drop));
        let v = match self.sched_share_live() {
            true => hooks::sched_share(self, f, size, share, drop)
                .emit(self)
                .op(),
            false => {
                self.share_off_live();
                hooks::share_off(self, f, size, share, drop).emit(self).op()
            }
        };
        self.assign(Place::local(out), Rvalue::Cast(v, Ty::Ptr));
        Operand::Copy(Place::local(out))
    }

    /// The executor's job `r` with `args` (result into `dest`), through its hook.
    pub(super) fn sched_job(&mut self, r: Job, args: Vec<Operand>, dest: Option<Place>) {
        // A program that runs nothing on the executor has no node of it to peek at, and its hooks
        // are neither loaded nor checked (#2880). Every promise there prints as pending: only a
        // holder awaited until it settled shows its result, and nothing is awaited without the
        // executor (an `await` makes its tasks live), so the peek is 0 with no call (#2196 9f:
        // the runtime has no peek).
        if r == Job::FutPeek && !self.sched_hook_live(velt_common::std_hook!(sched_peek)) {
            if let Some(d) = dest {
                self.assign(d, Rvalue::Use(cint(0, Ty::U8)));
            }
            return;
        }
        // Likewise a promise's identity and its aliases: without the executor no holder of its
        // hub exists. A holder of the off-task hub has its original's identity (share_off.velt,
        // #2196 J), and a converted promise nothing: with no holder in the executor's hub there
        // is nothing to alias (#2196 9e).
        if !self.sched_share_live() {
            match (r, args.as_slice()) {
                (Job::FutId, [f]) => {
                    self.share_off_live();
                    let f = self.as_usize(f.clone());
                    let v = hooks::share_off_id(self, ty::USize::arg(f)).emit(self).op();
                    if let Some(d) = dest {
                        self.assign(d, Rvalue::Use(v));
                    }
                    return;
                }
                (Job::FutAlias | Job::FutViews, _) => return,
                _ => {}
            }
        }
        let ret = r.ret();
        if matches!(r, Job::FutStart | Job::FutStartRejecting | Job::FutDetach) {
            self.cx.sched_does(TASKS);
        }
        // A job that observes `await` steps (await_order.rs, #3081).
        if let Some(s) = observer_of(r) {
            self.cx.sched_does(s);
        }
        if matches!(r, Job::AwaitTick | Job::AllTick) {
            self.cx.sched_does(STEPS);
        }
        let v = match (r, <[Operand; 5]>::try_from(args.clone())) {
            (Job::FutBox, Ok([poll, drop, state, size, align])) => {
                let [poll, drop, state] = [poll, drop, state].map(|o| self.as_usize(o));
                let c = hooks::sched_box(
                    self,
                    ty::USize::arg(poll),
                    ty::USize::arg(drop),
                    ty::USize::arg(state),
                    ty::U64::arg(size),
                    ty::U64::arg(align),
                );
                Some(c.emit(self).op())
            }
            _ => match (r, args.as_slice()) {
                (Job::FutStart | Job::FutStartRejecting, [f, rdrop]) => {
                    let (f, rdrop) = (self.as_usize(f.clone()), self.as_usize(rdrop.clone()));
                    let rejecting =
                        Operand::Const(Const::Bool(r == Job::FutStartRejecting), Ty::Bool);
                    hooks::sched_start(
                        self,
                        ty::USize::arg(f),
                        ty::USize::arg(rdrop),
                        ty::Bool::arg(rejecting),
                    )
                    .emit(self);
                    None
                }
                (Job::FutDetach, [f, qdrop]) => {
                    let (f, qdrop) = (self.as_usize(f.clone()), self.as_usize(qdrop.clone()));
                    hooks::sched_detach(self, ty::USize::arg(f), ty::USize::arg(qdrop)).emit(self);
                    None
                }
                (Job::FutTransfer, [f, glue]) => {
                    let (f, glue) = (self.as_usize(f.clone()), self.as_usize(glue.clone()));
                    hooks::sched_transfer(self, ty::USize::arg(f), ty::USize::arg(glue)).emit(self);
                    None
                }
                (Job::FutAlias, [w, inner, quiet]) => {
                    let (w, inner) = (self.as_usize(w.clone()), self.as_usize(inner.clone()));
                    let quiet = self.as_usize(quiet.clone());
                    let (w, inner, quiet) = (
                        ty::USize::arg(w),
                        ty::USize::arg(inner),
                        ty::USize::arg(quiet),
                    );
                    hooks::sched_fut_alias(self, w, inner, quiet).emit(self);
                    None
                }
                (Job::FutViews, [on]) => {
                    hooks::sched_fut_views(self, ty::U8::arg(on.clone())).emit(self);
                    None
                }
                (Job::FutId, [f]) => {
                    let f = self.as_usize(f.clone());
                    Some(hooks::sched_fut_id(self, ty::USize::arg(f)).emit(self).op())
                }
                (Job::FutsHandled, [futs, n, qdrop]) => {
                    let (futs, qdrop) = (self.as_usize(futs.clone()), self.as_usize(qdrop.clone()));
                    let n = n.clone();
                    let c = hooks::sched_handled(
                        self,
                        ty::USize::arg(futs),
                        ty::U64::arg(n),
                        ty::USize::arg(qdrop),
                    );
                    c.emit(self);
                    None
                }
                (Job::FutPeek, [f]) => {
                    let f = self.as_usize(f.clone());
                    Some(hooks::sched_peek(self, ty::USize::arg(f)).emit(self).op())
                }
                (Job::SpawnTarget, [w]) => {
                    hooks::sched_pinned(self, ty::I64::arg(w.clone())).emit(self);
                    None
                }
                // A stored `yieldNow()` (sched_yield.velt `schedYieldFut`): a leaf ready on its
                // second poll.
                (Job::YieldNowFut, []) => Some(hooks::sched_yield_fut(self).emit(self).op()),
                (Job::Sleep, [ms]) => Some(
                    hooks::sched_sleep(self, ty::I64::arg(ms.clone()))
                        .emit(self)
                        .op(),
                ),
                (Job::AwaitTick, [cx]) => {
                    let cx = self.as_usize(cx.clone());
                    Some(
                        hooks::sched_await_tick(self, ty::USize::arg(cx))
                            .emit(self)
                            .op(),
                    )
                }
                (Job::AllTick, [cx, place, settled]) => {
                    let cx = self.as_usize(cx.clone());
                    let c = hooks::sched_all_tick(
                        self,
                        ty::USize::arg(cx),
                        ty::U64::arg(place.clone()),
                        ty::Bool::arg(settled.clone()),
                    );
                    Some(c.emit(self).op())
                }
                (Job::AllBehind, [i, j, wraps]) => {
                    let (i, j) = (self.as_usize(i.clone()), self.as_usize(j.clone()));
                    let (i, j) = (ty::USize::arg(i), ty::USize::arg(j));
                    let c = hooks::sched_all_behind(self, i, j, ty::Bool::arg(wraps.clone()));
                    Some(c.emit(self).op())
                }
                // `Promise.all` over an array (sched_all.velt `schedAll`, #2944): `Job::All` has no
                // result drop.
                (
                    Job::All | Job::AllWithDrop | Job::AllOrReject,
                    [futs, n, size, results, rest @ ..],
                ) => {
                    let rdrop = match rest {
                        [d] => self.as_usize(d.clone()),
                        _ => self.as_usize(cint(0, Ty::Ptr)),
                    };
                    let (futs, results) =
                        (self.as_usize(futs.clone()), self.as_usize(results.clone()));
                    let reject = Operand::Const(Const::Bool(r == Job::AllOrReject), Ty::Bool);
                    let c = hooks::sched_all(
                        self,
                        ty::USize::arg(futs),
                        ty::U64::arg(n.clone()),
                        ty::U64::arg(size.clone()),
                        ty::USize::arg(results),
                        ty::USize::arg(rdrop),
                        ty::Bool::arg(reject),
                    );
                    Some(c.emit(self).op())
                }
                // `Promise.race` and `Promise.any` over an array (sched_race.velt `schedRace`),
                // with the result's drop when lowering gave one (`Job::Race`'s has none).
                (Job::Race | Job::RaceOk, [futs, n, size, rest @ ..]) => {
                    let rdrop = match rest {
                        [d] => self.as_usize(d.clone()),
                        _ => self.as_usize(cint(0, Ty::Ptr)),
                    };
                    let futs = self.as_usize(futs.clone());
                    let first_ok = Operand::Const(Const::Bool(r == Job::RaceOk), Ty::Bool);
                    let c = hooks::sched_race(
                        self,
                        ty::USize::arg(futs),
                        ty::U64::arg(n.clone()),
                        ty::U64::arg(size.clone()),
                        ty::USize::arg(rdrop),
                        ty::Bool::arg(first_ok),
                    );
                    Some(c.emit(self).op())
                }
                // A JS host's turns and host promises on the executor in Velt (sched_host.velt).
                (Job::HostMain, [poll, state, size, _align, finish]) => {
                    let [poll, state, finish] =
                        [poll, state, finish].map(|o| self.as_usize(o.clone()));
                    let stay = cint(i128::from(self.cx.boxing.fn_props.get()), Ty::U64);
                    hooks::sched_host_main(
                        self,
                        ty::USize::arg(poll),
                        ty::USize::arg(state),
                        ty::U64::arg(size.clone()),
                        ty::USize::arg(finish),
                        ty::U64::arg(stay),
                    )
                    .emit(self);
                    None
                }
                (Job::HostPromise, [id]) => Some(
                    hooks::sched_host_promise(self, ty::U32::arg(id.clone()))
                        .emit(self)
                        .op(),
                ),
                (Job::AwaitReady, [ticket, cx]) => {
                    let (ticket, cx) = (ticket.clone(), self.as_usize(cx.clone()));
                    let c =
                        hooks::sched_await_ready(self, ty::U64::arg(ticket), ty::USize::arg(cx));
                    Some(c.emit(self).op())
                }
                _ => super::ice("an executor job with other arguments"),
            },
        };
        if let (Some(v), Some(d)) = (v, dest) {
            self.assign(d, Rvalue::Cast(v, ret));
        }
    }

    /// A call of extern `symbol` (one of [`EXTERNS`]) with `args`, of result type `ret`, as the
    /// executor in Velt's hook.
    pub(super) fn sched_extern(
        &mut self,
        symbol: &str,
        args: &[velt_sema::hir::Expr],
        ret: velt_sema::hir::TyId,
    ) -> Operand {
        let raw = std::mem::take(&mut self.raw_leaf);
        let ops: Vec<Operand> = args.iter().map(|a| self.expr(a)).collect();
        // `queueMicrotask` / a `then` callback's turn, and a `resolve` called later, observe
        // `await` steps (await_order.rs `OBSERVERS`, #3081).
        if let Some(s) = (super::async_fn::await_order::OBSERVERS.iter()).find(|s| **s == symbol) {
            self.cx.sched_does(s);
        }
        let arg = |i: usize| {
            ops.get(i)
                .cloned()
                .unwrap_or_else(|| super::ice("an executor extern with fewer arguments"))
        };
        let fut = match symbol {
            "velt_sched_keep_alive_acquire" => {
                return hooks::sched_keep_alive_acquire(self).emit(self).op()
            }
            "velt_sched_keep_alive_release" => {
                return hooks::sched_keep_alive_release(self).emit(self).op()
            }
            UNREF_DUE => hooks::sched_unref_due(self).emit(self).op(),
            "velt_sched_microtask" => hooks::sched_microtask(self).emit(self).op(),
            "velt_sched_latch_wait" => hooks::sched_latch_wait(self, ty::U64::arg(arg(0)))
                .emit(self)
                .op(),
            "velt_sched_timer_turn" => {
                let (h, gate) = (arg(0), arg(1));
                hooks::sched_timer_turn(self, ty::U64::arg(h), ty::U64::arg(gate))
                    .emit(self)
                    .op()
            }
            "velt_sched_latch_new" => return hooks::sched_latch_new(self).emit(self).op(),
            "velt_sched_latch_free" => {
                return hooks::sched_latch_free(self, ty::U64::arg(arg(0)))
                    .emit(self)
                    .op();
            }
            "velt_sched_latch_open" => {
                return hooks::sched_latch_open(self, ty::U64::arg(arg(0)))
                    .emit(self)
                    .op();
            }
            "velt_sched_timer_new" => {
                return hooks::sched_timer_new(self, ty::I64::arg(arg(0)))
                    .emit(self)
                    .op();
            }
            "velt_sched_timer_again" => {
                let (h, ms) = (arg(0), arg(1));
                return hooks::sched_timer_again(self, ty::U64::arg(h), ty::I64::arg(ms))
                    .emit(self)
                    .op();
            }
            "velt_sched_timer_clear" => {
                return hooks::sched_timer_clear(self, ty::U64::arg(arg(0)))
                    .emit(self)
                    .op();
            }
            "velt_sched_uncaught_now" => return hooks::sched_uncaught_now(self).emit(self).op(),
            "velt_sched_task_id" => return hooks::sched_task_id(self).emit(self).op(),
            "velt_sched_timer_free" => {
                return hooks::sched_timer_free(self, ty::U64::arg(arg(0)))
                    .emit(self)
                    .op();
            }
            _ => super::ice("an executor extern without a hook"),
        };
        let d = self.temp(Ty::Ptr);
        self.assign(Place::local(d), Rvalue::Cast(fut, Ty::Ptr));
        self.leaf_promise(d, ret, raw)
    }
}

impl super::Cx<'_> {
    /// Is `d` one of the runtime's declarations [`FnLower::sched_extern`] calls?
    pub(super) fn executor_extern(&self, d: velt_sema::hir::DefId) -> bool {
        matches!(self.hir.def(d), velt_sema::hir::Def::ExternFn(x)
            if EXTERNS.contains(&x.symbol.as_str()) && x.c.is_none())
    }
}

/// The job of await_order.rs `OBSERVERS` that `r` is, when it can make a task's await word
/// non-0.
fn observer_of(r: Job) -> Option<&'static str> {
    use super::async_fn::await_order as order;
    Some(match r {
        Job::FutStart => order::START,
        Job::FutStartRejecting => order::START_REJECTING,
        Job::FutDetach => order::DETACH,
        Job::Race => order::RACE,
        Job::RaceOk => order::RACE_OK,
        Job::AllOrReject => order::ALL_OR_REJECT,
        _ => return None,
    })
}

/// What the program does with the executor, once one of its functions does ([`Cx::sched_does`]):
/// calls one of its task or timer hooks, starts a promise or a task, takes `await` steps.
pub(super) const USED: &str = "used";
pub(super) const TASKS: &str = "tasks";
const STEPS: &str = "steps";

/// `what` of [`Cx::sched_does`] by its text (keep/take.rs).
pub(super) fn doing(what: &str) -> Option<&'static str> {
    use super::async_fn::await_order::{INLINE_ALL, INLINE_ALL_AWAITS, OBSERVERS};
    ([USED, TASKS, STEPS, INLINE_ALL, INLINE_ALL_AWAITS].into_iter())
        .chain(OBSERVERS.iter().copied())
        .find(|s| *s == what)
}

impl super::Cx<'_> {
    /// The function being built does `what` with the executor: [`USED`], [`TASKS`], [`STEPS`], or
    /// something that observes `await` steps (await_order.rs).
    pub(super) fn sched_does(&mut self, what: &'static str) {
        super::record::named("sched", || super::record::Say::say(what));
        match what {
            USED => self.sched_used = true,
            TASKS => self.sched_tasks = true,
            STEPS => self.sched_steps = true,
            _ => _ = self.sched_observers.insert(what),
        }
    }
}
