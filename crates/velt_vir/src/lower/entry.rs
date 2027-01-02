//! The exported entry `velt_main() -> i32`: calls the user `main` and returns its `i32` result,
//! or 0 for a `void` main. An error escaping a throwing `main` prints `Uncaught <Name>: <message>`
//! for an `Error` (Node's first line), or `Uncaught <value>` for any other thrown value as
//! `console.log` prints it (Node prints `a string` for `throw "a string"`), to stderr, is dropped,
//! and makes the process exit with 1. An `async main` runs its state machine with
//! `schedBlockOn` (state on `velt_main`'s stack) and reads the result at `state + 0`. So does
//! a synchronous `main` of a program that starts promises or tasks (timers, microtasks, `spawn`):
//! its root task (`SyncMainRoot`) calls `main` and stores the result, so what `main` starts runs
//! on that task, as in Node, where `main end` prints before the callbacks `main` queued. A
//! program that never does calls `main` directly.
//!
//! Before it returns, `velt_main` hands the runtime the function releasing what static atomics
//! hold at exit, when there are any (static_atomic.rs), and flushes stdout (`flushForExit`,
//! stdout.rs), at each of its returns.
//!
//! On a JS host (`wasm32-unknown-unknown`) the thread cannot wait: instead of blocking on it,
//! `velt_main` hands the root to std's `schedHostMain` (lower/sched.rs) with
//! the code that runs after it (`MainFinish`: the uncaught error, the exit code), which the turns
//! call when the root is done, in whichever turn of the host that is (sched_host.velt).

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::glue::SLOT_NAME;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::job::Job;
use super::operand::proj;
use super::{cint, FnLower, ScopeKind, Work};
use crate::vir::{self, BinOp, Function, Linkage, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl<'c, 'h> FnLower<'c, 'h> {
    pub(super) fn build_main(cx: &'c mut super::Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let native = !lw.cx.target.trim().starts_with("wasm");
        // First thing on a native target, the process's own start (std's `processStart`): the C
        // `main` only calls `velt_main` (velt_codegen_cl `entry.rs`). WebAssembly's start
        // calls it too (velt_codegen_llvm `wasm_entry`).
        if native {
            hooks::process_start(&mut lw).emit(&mut lw);
        }
        // Before any string can be freed: the runtime's position cache reads std's epoch.
        lw.register_statics();
        // Before any object is released: the cycle collector's table (glue/cycle_desc.rs).
        lw.register_cycle_table();
        // Before the first block: std's allocator sets mimalloc up, and its checking variant
        // reads its variables (`LowerOptions::heap_checks`). Every native build with the hooks.
        if lw.cx.heap_hooks && native {
            hooks::heap_start(&mut lw).emit(&mut lw);
        }
        // Every exit (`endProcess`, std's and lowering's alike) reports and checks first.
        if lw.cx.heap_checks {
            lw.cx.heap_exit_hook();
        }
        // Before any object is allocated: an unset array field starts as this box (#4320).
        lw.init_undefined_array();
        // Before any other Velt code: every run-time CPU check reads the word this computes.
        lw.cpu_start();
        // Before any C code (natives' setup, initializers) can start a thread that calls back.
        lw.mark_program_thread();
        // Whether stdout is a terminal, asked before any task can write (std/lang/hooks/stdout.velt).
        lw.init_output();
        // In a program that hands C Velt code to call: the threads' stdout buffers are listed,
        // for an uncaught error on a C library's thread (std/lang/hooks/stdout_threads.velt).
        if lw.cx.hir.c_callbacks() {
            super::hook_calls::track_threads(&mut lw).emit(&mut lw);
        }
        // `performance.now()`'s time origin, in a program that reads a clock: as near the start
        // of the process as Velt code gets (std/lang/hooks/clock.velt).
        let clock = velt_common::std_hooks::hook_index::clock_start;
        if lw.cx.demands(clock) {
            hooks::clock_start(&mut lw, velt_common::std_hooks::Construct::Clock).emit(&mut lw);
        }
        let Some(def) = lw.cx.hir.entry() else {
            lw.exit_main(cint(0, Ty::I32));
            return lw.finish_export();
        };
        // Every module's initializers run before `main`, as Node evaluates the modules first
        // (one module state per process; an async `main` hands it to the tasks).
        lw.init_module_state();
        let f = lw.cx.fn_def(def);
        if f.is_async {
            lw.push_scope(ScopeKind::Block);
            lw.state_promises();
            let code = lw.run_async_main(def);
            lw.sched_finish(&code);
            if !lw.cx.library {
                lw.fn_props_exit();
            }
            lw.exit_main(code);
            lw.scopes.clear();
            return lw.finish_export();
        }
        let (ret, throws) = (f.ret, lw.cx.fn_throws(def, &[]));
        let abi = lw.cx.ret_abi(ret, throws);
        lw.push_scope(ScopeKind::Block);
        // Whether `main` (or a module initializer) reaches promises or tasks: everything else is
        // built by now except what the module initializers call. Module state's accesses still
        // wait (`Cx::drain`): whether the program runs on the executor is known after `main`.
        lw.cx.drain(false);
        let code = if lw.cx.reaches_tasks() {
            lw.state_promises();
            let s = lw.temp(sync_root_ty(abi.ret, abi.out, throws));
            let root = super::cfunc(lw.cx.func(Work::SyncMainRoot));
            match lw.run_root(root, s) {
                Some(_) => {
                    let code = lw.sync_main_tail(s, ret, throws);
                    lw.sched_finish(&code);
                    code
                }
                None => cint(0, Ty::I32),
            }
        } else {
            let code = lw.call_main(def, None);
            if lw.cx.module_state_needed() && lw.module_exit_live() {
                // Garbage of now first: its disposes may read module state.
                lw.cycles_exit();
                // The blocks go at a normal end with the debug counters on (module_blocks.velt),
                // as `sched_finish` drops them in a program that reaches tasks.
                let c = lw.rvalue_temp(Ty::I32, Rvalue::Use(code.clone()));
                hooks::module_exit(&mut lw, ty::I32::arg(c)).emit(&mut lw);
            }
            code
        };
        if !lw.cx.library {
            lw.fn_props_exit();
        }
        lw.exit_main(code);
        lw.scopes.clear();
        lw.finish_export()
    }

    /// The end of `velt_main` (or, on a JS host, of the code after its root) with exit code
    /// `code`: stdout is flushed first, after everything else the program does.
    fn exit_main(&mut self, code: Operand) {
        if self.cx.library {
            // The host has the thread back; the end is `MainFinish`'s (`velt_end`). No flush for an
            // exit, after which what the other threads print is dropped: the program runs on.
            self.terminate(Terminator::Return(code));
            return;
        }
        self.end_main(code);
    }

    /// The end of the program with exit code `code`.
    fn end_main(&mut self, code: Operand) {
        // Module state is dropped by now where it is at all (`module_exit`, `sched_finish`: a run
        // that counts its blocks): what it held of cyclic garbage is in the root set outside every
        // task (glue/cycle_desc.rs).
        self.cycles_exit();
        self.flush_for_exit();
        self.heap_end(&code);
        self.terminate(Terminator::Return(code));
    }

    /// With std's checking allocator (`LowerOptions::heap_checks`), its end: `heapEnd(code,
    /// table)`, the process statics' table (`register_statics`) when it has a release to call,
    /// else null.
    fn heap_end(&mut self, code: &Operand) {
        if !self.cx.heap_checks || self.dead() {
            return;
        }
        let table = match self.cx.statics_table {
            Some(id) => Operand::Const(vir::Const::Static(id), Ty::Ptr),
            None => cint(0, Ty::Ptr),
        };
        let table = self.rvalue_temp(Ty::U64, Rvalue::Cast(table, Ty::U64));
        let code = self.rvalue_temp(Ty::I32, Rvalue::Use(code.clone()));
        hooks::heap_end(self, ty::I32::arg(code), ty::USize::arg(table)).emit(self);
    }

    /// Calls the synchronous `main` `def`: with `state` (the root of `SyncMainRoot`), stores its
    /// result there; else yields the exit code.
    fn call_main(&mut self, def: DefId, state: Option<vir::Local>) -> Operand {
        let f = self.cx.fn_def(def);
        let (ret, throws) = (f.ret, self.cx.fn_throws(def, &[]));
        // A synchronous `main` runs outside read mode (`Work::Checked`).
        let fid = self.cx.func_for_direct(def, vec![], super::LkMode::Plain);
        let abi = self.cx.ret_abi(ret, throws);
        let callee = vir::Callee::Func(fid);
        let never = self.cx.is_never(ret) && throws.is_none();
        match (abi.out, throws) {
            (Some(out), Some(err)) => {
                if let Some(sp) = state {
                    self.call(callee, vec![Operand::Copy(Place::local(sp))], None, false);
                    return cint(0, Ty::I32);
                }
                let tmp = self.temp(out);
                let a = self.addr(Place::local(tmp));
                self.call(callee, vec![a], None, false);
                self.uncaught_check(tmp, ret, err)
            }
            (_, _) if abi.ret == Ty::I32 => {
                let d = match state {
                    Some(sp) => proj(&Place::local(sp), Proj::Deref(Ty::I32)),
                    None => Place::local(self.temp(Ty::I32)),
                };
                self.call(callee, vec![], Some(d.clone()), never);
                Operand::Copy(d)
            }
            _ => {
                self.call(callee, vec![], None, never);
                cint(0, Ty::I32)
            }
        }
    }

    /// `(state, cx) -> READY`: the root task of a synchronous `main` that reaches promises or
    /// tasks (`build_main`).
    pub(super) fn build_sync_main_root(cx: &'c mut super::Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        lw.new_local(Ty::Ptr, Some("cx".into()));
        let def = lw
            .cx
            .hir
            .entry()
            .unwrap_or_else(|| super::ice("a main root without a main"));
        lw.push_scope(ScopeKind::Block);
        lw.call_main(def, Some(state));
        lw.terminate(Terminator::Return(cint(1, Ty::U32)));
        lw.scopes.clear();
        lw.finish("_Gsync_main_root".into(), vec![Ty::Ptr, Ty::Ptr], Ty::U32)
    }

    /// The root task `poll` with its state in `s` (unpolled): natively `schedBlockOn`, and
    /// the state's address (the code after it follows); on a JS host `schedHostMain`, and
    /// `None` (the turns run the code after it, `MainFinish`; module docs).
    fn run_root(&mut self, poll: Operand, s: vir::Local) -> Option<Operand> {
        let a = self.addr(Place::local(s));
        let js_host = super::host::js_host(&self.cx.target);
        if self.cx.library {
            let (size, _) = self.cx.size_align(self.locals[s.0 as usize].ty);
            self.library_root(poll, &a, size as u64);
            return None;
        }
        if !js_host {
            self.foreign_root(&a);
            self.sched_block_on(poll, a.clone());
            return Some(a);
        }
        let (size, align) = self.cx.size_align(self.locals[s.0 as usize].ty);
        let finish = super::cfunc(self.cx.func(Work::MainFinish));
        let size = cint(size as i128, Ty::U64);
        let args = vec![poll, a, size, cint(align as i128, Ty::U64), finish];
        self.sched_job(Job::HostMain, args, None);
        None
    }

    /// `(state: ptr) -> i32`: the code after the root of `main` is done, on a JS host (module
    /// docs), or natively from std when the root failed while the first thread is lent to a
    /// foreign loop (entry_foreign.rs): the exit code, or the uncaught error.
    pub(super) fn build_main_finish(cx: &'c mut super::Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        let def = (lw.cx.hir.entry()).unwrap_or_else(|| super::ice("a main root without a main"));
        lw.push_scope(ScopeKind::Block);
        let f = lw.cx.fn_def(def);
        let code = if f.is_async {
            lw.async_main_tail(def, Operand::Copy(Place::local(state)))
        } else {
            let (ret, throws) = (f.ret, lw.cx.fn_throws(def, &[]));
            let abi = lw.cx.ret_abi(ret, throws);
            let ty = sync_root_ty(abi.ret, abi.out, throws);
            let s = lw.temp(ty);
            let st = proj(&Place::local(state), Proj::Deref(ty));
            lw.assign(Place::local(s), Rvalue::Use(Operand::Copy(st)));
            lw.sync_main_tail(s, ret, throws)
        };
        if lw.cx.library {
            lw.fn_props_exit();
        }
        lw.end_main(code);
        lw.scopes.clear();
        lw.finish("_Gmain_finish".into(), vec![Ty::Ptr], Ty::I32)
    }

    /// The exit code of a synchronous `main` whose root (`SyncMainRoot`) stored its result in
    /// `s`.
    fn sync_main_tail(
        &mut self,
        s: vir::Local,
        ret: hir::TyId,
        throws: Option<hir::TyId>,
    ) -> Operand {
        let abi = self.cx.ret_abi(ret, throws);
        match throws {
            Some(err) if abi.out.is_some() => self.uncaught_check(s, ret, err),
            _ if abi.ret == Ty::I32 => Operand::Copy(Place::local(s)),
            _ => cint(0, Ty::I32),
        }
    }

    /// The root of `async main`; yields the exit code.
    fn run_async_main(&mut self, def: hir::DefId) -> Operand {
        let info = self
            .cx
            .async_info(def, &[])
            .unwrap_or_else(|| super::ice("async main has no state layout"));
        let s = self.temp(Ty::Agg(info.state));
        self.init_state(def, &info, &Place::local(s), vec![], false);
        match self.run_root(super::cfunc(info.poll), s) {
            Some(a) => self.async_main_tail(def, a),
            None => cint(0, Ty::I32),
        }
    }

    /// The exit code of `async main` whose state is at `a`.
    fn async_main_tail(&mut self, def: hir::DefId, a: Operand) -> Operand {
        let info = self
            .cx
            .async_info(def, &[])
            .unwrap_or_else(|| super::ice("async main has no state layout"));
        let f = self.cx.fn_def(def);
        let ret = self.cx.async_result(f);
        let res = proj(&self.operand_place(a, Ty::Ptr), Proj::Deref(info.result));
        match self.cx.fn_throws(def, &[]) {
            Some(err) => {
                let t = self.copy_to_temp(Operand::Copy(res), info.result);
                self.uncaught_check(t, ret, err)
            }
            None if info.result == Ty::I32 => Operand::Copy(res),
            None => cint(0, Ty::I32),
        }
    }

    fn finish_export(self) -> Function {
        let mut f = self.finish("velt_main".into(), vec![], Ty::I32);
        f.linkage = Linkage::Export;
        f
    }

    /// Handle the `Result` of a throwing `main`; yields the exit code: 1 after reporting an
    /// uncaught error, else the Ok case's. Both go on to what follows `main` (the module state's
    /// drop with the debug counters on, `moduleExit` or `schedFinish`, #3878).
    pub(super) fn uncaught_check(&mut self, res: vir::Local, ret: TyId, err: TyId) -> Operand {
        let rty = self.cx.intern(TyKind::Result(ret, err));
        let rp = Place::local(res);
        let tag = Operand::Copy(proj(&rp, Proj::Field(0)));
        let is_err = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
        let code = Place::local(self.temp(Ty::I32));
        let (err_bb, ok_bb, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_err, err_bb, ok_bb);
        self.switch_to(err_bb);
        let ev = self.cx.view(rty, 1);
        let ep = proj(&proj(&rp, Proj::Cast(ev)), Proj::Field(1));
        // Keep the reporter's scratch space out of the frame of an inlined main.
        // Its caller still has to run the module and scheduler cleanup.
        if self.cx.hir.types().one_error.is_some() && self.cx.ty(err) == Ty::Ptr {
            let f = self.cx.func(Work::Glue(super::glue::Glue::ReportMain, err));
            self.call(vir::Callee::Func(f), vec![Operand::Copy(ep)], None, false);
        } else {
            self.report_uncaught(&ep, err);
            self.drop_glue(ep, err);
        }
        self.store(code.clone(), cint(1, Ty::I32));
        self.goto(join);
        self.switch_to(ok_bb);
        let ok = match self.cx.ty(ret) {
            Ty::I32 => {
                let ov = self.cx.view(rty, 0);
                Operand::Copy(proj(&proj(&rp, Proj::Cast(ov)), Proj::Field(1)))
            }
            _ => cint(0, Ty::I32),
        };
        self.store(code.clone(), ok);
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(code)
    }

    pub(super) fn report_main_body(&mut self, err: vir::Local, ty: TyId) {
        let ep = Place::local(err);
        self.report_uncaught(&ep, ty);
        self.drop_glue(ep, ty);
        self.terminate(Terminator::Return(super::unit()));
    }

    /// `Uncaught <Name>: <message>` (an `Error`) or `Uncaught <value>` (anything else) on stderr
    /// for the error value at `ep` (for a union, of the member it holds).
    pub(super) fn report_uncaught(&mut self, ep: &Place, err: TyId) {
        self.report_uncaught_with(|lw, buf| lw.push_error_text(buf, ep, err));
    }

    pub(super) fn report_uncaught_with(&mut self, error_text: impl FnOnce(&mut Self, &Operand)) {
        // Only the first uncaught error is reported: another thread failing at the same time
        // waits for the process to end.
        self.claim_report();
        // Built whole and written in one write, so no other thread's output lands inside it.
        let (_, buf) = self.new_strbuf(0);
        self.push_text(&buf, "Uncaught ");
        error_text(self, &buf);
        self.push_throw_loc(&buf);
        self.push_text(&buf, "\n");
        const STR: Ty = Ty::Agg(crate::vir::STR_AGG);
        let text = self.temp(STR);
        let tp = self.addr(Place::local(text));
        self.strbuf_finish_at(buf, tp.clone());
        // Past the writer's lock: a thread blocked in a stdout write may hold it.
        hooks::uncaught_write(self, ty::Str::arg(tp.clone())).emit(self);
        self.str_drop_at(tp);
    }

    /// What an uncaught report writes after `Uncaught ` for the error value at `ep` (for a
    /// union, of the member it holds), appended to the builder at `buf`: Node's header for an
    /// `Error`, else the value (the location follows: `push_throw_loc`). Also
    /// `Intrinsic::ErrorText`, so a test runner reports a caught error as it would be reported
    /// uncaught.
    pub(super) fn push_error_text(&mut self, buf: &Operand, ep: &Place, err: TyId) {
        if self.cx.is_union(err) {
            if self.common_error_root(err).is_some() && self.makes_errors() {
                return self.push_union_error_header(buf, ep, err);
            }
            let done = self.new_block();
            self.for_each_member(ep, err, |lw, payload, m| {
                let vt = lw.cx.ty(m);
                let p = match vt {
                    Ty::Unit => Place::local(lw.temp(Ty::U8)),
                    _ => Place::local(lw.copy_to_temp(payload, vt)),
                };
                lw.push_error_text(buf, &p, m);
                lw.goto(done);
            });
            self.switch_to(done);
            return;
        }
        if self.error_root(err).is_some() {
            match self.makes_errors() {
                true => self.push_error_or_thrown(buf, ep, err),
                // Never reached: the class's name alone, without its tables and std's header.
                false => {
                    let name = self.error_shown_class(err);
                    self.push_text(buf, &name);
                }
            }
        } else if self.cx.is_dynamic(err) {
            self.push_dynamic_thrown(buf, ep, err);
        } else {
            self.push_thrown_value(buf, ep, err);
        }
    }

    /// Does any code of the program make an `Error`? If none does, the hook that writes one's header is
    /// a stub (`Program::unchecked`), and no value of an error type exists. A type says otherwise: a
    /// call through a function value may throw by it (`TyTable::one_error`), whatever the program's
    /// functions do. Nor does an error come from std's prebuilt objects: only numbers, `bool`s and
    /// strings cross to one, and its entry points throw nothing (velt_common `std_hooks/prebuilt.rs`).
    fn makes_errors(&self) -> bool {
        let header = (self.cx).std_hook(velt_common::std_hook!(uncaught_header));
        self.cx.has_code(header)
    }

    /// The `Error` class every member of the union `err` extends, when they all do (the errors
    /// `velt/fs` throws: `IoError | RangeError | TypeError`).
    fn common_error_root(&mut self, err: TyId) -> Option<DefId> {
        let mut root = None;
        for k in 0..self.union_len(err) {
            let m = self.cx.variant_tys(err, k)[0];
            if self.cx.is_never(m) {
                continue;
            }
            let r = self.error_root(m)?;
            if root.is_some_and(|x| x != r) {
                return None;
            }
            root = Some(r);
        }
        root
    }

    /// [`push_error_text`](Self::push_error_text) for a union of `Error` classes extending one
    /// root: each member only names its class, and one call writes the header, so a `main`
    /// calling functions that throw three kinds of error has one header, not three.
    fn push_union_error_header(&mut self, buf: &Operand, ep: &Place, err: TyId) {
        const STR: Ty = Ty::Agg(crate::vir::STR_AGG);
        let obj = Place::local(self.temp(Ty::Ptr));
        let name = Place::local(self.temp(STR));
        let tail = self.new_block();
        self.for_each_member(ep, err, |lw, payload, m| {
            lw.assign(obj.clone(), Rvalue::Use(payload));
            let cls = lw.error_class_name(&obj, m);
            lw.assign(name.clone(), Rvalue::Use(Operand::Copy(cls)));
            lw.goto(tail);
        });
        self.terminate(Terminator::Unreachable);
        self.switch_to(tail);
        self.push_class_error_header(buf, &obj, &name);
    }

    /// A thrown `any` (or `unknown`) value at `ep`: Node's header for an `Error` it holds
    /// (`RangeError: outer`), else the value as [`push_thrown_value`](Self::push_thrown_value)
    /// writes it, appended to the builder at `buf`.
    fn push_dynamic_thrown(&mut self, buf: &Operand, ep: &Place, err: TyId) {
        // In a program no code of which makes an `Error` the value is none.
        let root = (self.cx.prelude_error()).filter(|_| self.makes_errors());
        let Some(root) = root else {
            return self.push_thrown_value(buf, ep, err);
        };
        let is_error = self.instance_test(ep, err, root);
        let (error_bb, value_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_error, error_bb, value_bb);
        self.switch_to(error_bb);
        let error = self.cx.intern(TyKind::Adt(root, vec![]));
        let obj = self.downcast_place(ep.clone(), (err, error));
        self.push_error_or_thrown(buf, &obj, error);
        self.goto(done);
        self.switch_to(value_bb);
        self.push_thrown_value(buf, ep, err);
        self.goto(done);
        self.switch_to(done);
    }

    /// A thrown value that is not an `Error` as Node reports it: as `console.log` prints it
    /// (`throw "a string"` reports `a string`, an object `{ code: 1 }`), a number as `String(x)`.
    pub(super) fn push_thrown_value(&mut self, buf: &Operand, ep: &Place, err: TyId) {
        // A thrown number is written as `String(x)` writes it (Node prints `0` for `throw -0`).
        let number = match self.cx.kind(err) {
            TyKind::Float(_) => true,
            TyKind::Option(e, _) => matches!(self.cx.kind(e), TyKind::Float(_)),
            _ => false,
        };
        if number {
            self.format_top(buf, ep, err);
        } else {
            self.log_top(buf, ep, err);
        }
    }

    /// The first line Node prints for an uncaught error of class `err` (extending the prelude
    /// `Error` class): `uncaughtHeader(e, <dynamic class name>)` (std/lang/hooks/error.velt), which writes
    /// `<name>: <message>` from the (possibly overridden) `name`, and the class in front when
    /// they differ (`E [TypeError]: m`).
    pub(super) fn push_error_header(&mut self, buf: &Operand, ep: &Place, err: TyId) {
        let cls = self.error_class_name(ep, err);
        self.push_class_error_header(buf, ep, &cls);
    }

    /// The name of the class of the error of class type `err` at `ep` that the header shows (a
    /// string the place holds, not owned).
    fn error_class_name(&mut self, ep: &Place, err: TyId) -> Place {
        // A standard library class stands for the error Node throws (`UrlError` for a
        // `TypeError`): named as that class, so the header is its `name` alone, as for
        // `JsonError`.
        let std_class = match self.cx.kind(err) {
            TyKind::Adt(d, _) => self.cx.std_error_class(d),
            _ => None,
        };
        let dynamic = match self.cx.kind(err) {
            TyKind::Adt(d, _) => std_class.is_none() && self.cx.has_header(d),
            _ => false,
        };
        if self.is_json_error(err) {
            // `JSON.parse`'s error stands for the `SyntaxError` Node throws: `SyntaxError: <m>`.
            let s = self.str_lit("SyntaxError");
            Place::local(self.copy_to_temp(s, Ty::Agg(crate::vir::STR_AGG)))
        } else if dynamic {
            let vt = self.obj_vtable(Operand::Copy(ep.clone()), err);
            let p = self.dispatch(vt, SLOT_NAME);
            let pp = self.operand_place(p, Ty::Ptr);
            Place {
                local: pp.local,
                proj: [Proj::Deref(Ty::Agg(crate::vir::STR_AGG))].into(),
            }
        } else {
            let name = self.error_shown_class(err);
            let s = self.str_lit(&name);
            Place::local(self.copy_to_temp(s, Ty::Agg(crate::vir::STR_AGG)))
        }
    }

    /// The name of error class `err` as an error of exactly that class shows it: a standard
    /// library class stands for the error Node throws ([`Self::error_class_name`]).
    pub(super) fn error_shown_class(&mut self, err: TyId) -> String {
        if self.is_json_error(err) {
            return "SyntaxError".to_string();
        }
        let std_class = match self.cx.kind(err) {
            TyKind::Adt(d, _) => self.cx.std_error_class(d),
            _ => None,
        };
        std_class.unwrap_or_else(|| self.cx.type_name(err))
    }

    /// The hook `uncaughtHeader(e, cls)` of the error at `ep` (a class extending `Error`),
    /// appended to the builder at `buf`.
    fn push_class_error_header(&mut self, buf: &Operand, ep: &Place, cls: &Place) {
        let e = ty::Error::arg(Operand::Copy(ep.clone()));
        let cls = ty::Str::arg(self.addr(cls.clone()));
        let text = hooks::uncaught_header(self, e, cls).emit(self).place();
        let a = self.addr(text.clone());
        self.push_str(buf, a);
        let str_ty = self.cx.str_ty();
        self.drop_glue(text, str_ty);
    }

    /// Is `err` the prelude's `JsonError` (what `JSON.parse` throws), not a class of that name?
    fn is_json_error(&mut self, err: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(err) else {
            return false;
        };
        self.cx.json_error_def() == Some(d)
    }

    /// ` at <path>:<line>:<col>` of the last `throw` on this thread, if recorded.
    pub(super) fn push_throw_loc(&mut self, buf: &Operand) {
        if self.cx.locs.is_none() {
            return;
        }
        let p = self.thrown_at();
        let known = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, Operand::Copy(Place::local(p)), cint(0, Ty::Ptr)),
        );
        let (write_bb, done) = (self.new_block(), self.new_block());
        self.branch(known, write_bb, done);
        self.switch_to(write_bb);
        self.push_str(buf, Operand::Copy(Place::local(p)));
        self.goto(done);
        self.switch_to(done);
    }

    /// The prelude `Error` class when class `err` is it or extends it.
    pub(super) fn error_root(&mut self, err: TyId) -> Option<DefId> {
        let TyKind::Adt(mut d, _) = self.cx.kind(err) else {
            return None;
        };
        if !self.cx.is_class(err) {
            return None;
        }
        // The root class: its fields are a prefix of every subclass's. `Error`'s start with
        // `message` and `#name` (std/prelude/errors.velt; `#extras` follows).
        while let Some(b) = self.cx.adt_def(d).base {
            let TyKind::Adt(bd, _) = self.cx.kind(b) else {
                return None;
            };
            d = bd;
        }
        let root = self.cx.adt_def(d);
        let is_error = (root.name == "Error" || root.name.ends_with("::Error"))
            && root.fields.len() >= 2
            && root.fields[0].name == "message"
            && root.fields[1].name == "#name";
        is_error.then_some(d)
    }
}

/// The type of the result a synchronous `main`'s root stores (`SyncMainRoot`).
pub(super) fn sync_root_ty(ret: Ty, out: Option<Ty>, throws: Option<hir::TyId>) -> Ty {
    match (out, throws) {
        (Some(out), Some(_)) => out,
        _ if ret == Ty::I32 => Ty::I32,
        _ => Ty::U8,
    }
}
