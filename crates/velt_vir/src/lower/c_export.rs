//! The functions C calls (`@export("c_name")`, #2203 step 5, docs/internals/design/c-ffi.md
//! "Exported functions"): for each `hir::CExport`, a function with the unmangled symbol `c_name`
//! (`Linkage::Export`) and the C signature sema checked, built whether or not Velt code reaches
//! it. Velt functions already use the target's C calling convention for scalars, so the function
//! only checks what crosses as a `declare c` call does in the other direction (c_call.rs): a
//! `Ptr<T>` parameter C passes `NULL` for stops the program (C has no non-null pointer, and the
//! word would read as `null`, #3094); pointers are the same word on both sides. It calls the
//! exported function as any call does, with its own ABI (a result through an out-pointer). C
//! structs by value cross as the target's C convention passes them (c_export_struct.rs), which
//! `Function::c_abi` states.
//!
//! A panic that reaches it ends the process: nothing unwinds into C (owner decision (b) on
//! #2649, until #2008). A panic ends the process anyway unless a `catchPanic` poll is up the
//! thread's stack, which only a C function called from Velt can put there; for that case the
//! function is marked `Function::stops_unwind`, and the backends abort when an unwind reaches it
//! (LLVM: a landing pad calling `abort`; Cranelift: no unwind information, so the unwinder can't
//! pass it).
//!
//! A module for a JS host keeps the program's as exports of the module, which JavaScript calls by
//! their names with numbers (`crate::wasm::is_program_export`). A C struct has no form there, and
//! WASI's modules have no C callers to link with: those are errors.

use velt_sema::hir::{self, CTy, ExprKind as E, LocalId, UseMode};

use super::c_call;
use super::c_export_struct::Arrives;
use super::hook_calls as hooks;
use super::{unit, Cx, FnLower, LInfo, LState, Work};
use crate::vir::{Const, Function, Linkage, Operand, Rvalue, Terminator, Ty};

/// The prefix of the executor in Velt's exports (std/lang/hooks/sched*.velt), which the runtime
/// calls into when a program runs on it.
const SCHED_EXPORTS: &str = "std_sched_";

/// Std's exports that run no task code, so the executor holds nothing around their calls: the
/// stdout writer's flush at the end of the process or of a thread (std/lang/hooks/out_native.velt
/// `flushAtExit`) writes bytes and frees blocks. Every native program that prints registers it at
/// its start, and the hold's release (sched_foreign.velt) reaches the whole executor. The checking
/// allocator's fault handlers (std/lang/hooks/heap_check_guard_*.velt), installed by every build
/// that links a debug runtime, report a fault or put the previous handler back.
const UNHELD_EXPORTS: &[&str] = &[
    "std_stdout_flush_at_exit",
    "velt_flush",
    "std_heap_check_fault",
    "std_heap_check_exception",
];

/// What a library's host calls (std/lang/hooks/sched_library.velt): the program's start, turn and
/// end themselves, no call into it.
const LIBRARY_EXPORTS: &[&str] = &[
    "velt_start",
    "velt_run_ready",
    "velt_fd",
    "velt_end",
    "velt_on_fault",
];

/// The exports of the modules std calls by role (`hookCall`, #2882), which a program loads only
/// when live code calls them, as std loaded on demand does (the blocking pool's thread function).
/// Not seeded with the executor's: what starts their threads takes their address
/// (`exportedAddress`), which builds them. So a program loaded with std up front, where these
/// modules are loaded whatever it calls, builds the same functions as on demand.
const BY_ROLE_EXPORTS: &[&str] = &["std_sched_blocking"];

/// A JS host's host-promise leaf (sched_host.velt `hostPoll`, `hostDrop`), whose functions call the
/// glue: built by its `exportedAddress` only, never seeded (WASI loads the file too, unused).
const HOST_LEAF_EXPORTS: &[&str] = &["std_sched_host_poll", "std_sched_host_drop"];

/// The functions a JS host's glue calls: the turns (sched_host.velt, `velt_turn()` and
/// `velt_settle(id)`) and the conversions of host functions' values (std/host/rt.velt,
/// `velt_host_str_ptr` and the others, rt_abi.md "Host values"): module exports of a JS host's
/// program whose std defines them (velt_link exports each if defined), and nowhere else.
const JS_HOST_EXPORTS: &[&str] = &[
    "velt_flush",
    "velt_turn",
    "velt_settle",
    "velt_host_str_ptr",
    "velt_host_str_len",
    "velt_host_alloc",
    "velt_host_str_new",
    "velt_host_bytes_new",
];

/// The name by which a module gives its host the memory.
const MEMORY: &str = "memory";

/// The C library's allocator as std defines it in a WebAssembly program of several threads
/// (std/lang/hooks/heap_threads_c.velt), whose one heap every thread uses: wasi-libc's is made for one
/// thread. Exports by name, so that the linker takes none of the library's.
const C_HEAP: &[&str] = &["malloc", "calloc", "realloc", "aligned_alloc", "free"];

/// The functions of wasi-libc std may call on a JS host: those that import nothing from WASI.
pub(super) const JS_HOST_C: &[&str] = &[
    "malloc",
    "calloc",
    "realloc",
    "aligned_alloc",
    "free",
    "memcpy",
    "memmove",
    "memset",
    "memchr",
];

/// Does a module built for a JS host export std's C function `name`?
pub(crate) fn js_host_export(name: &str) -> bool {
    JS_HOST_EXPORTS.contains(&name) || C_HEAP.contains(&name)
}

/// std's exports that only std's own code hands to C, by their address (`exportedAddress`, which
/// builds them): a thread's end call giving its `RwLock` record back (rw_end.velt `threadEnd`,
/// which a thread's first read asks for). Not seeded, so a program loaded with std up front,
/// where rw_end.velt is loaded whatever it calls, builds the same functions as on demand.
const ADDRESS_EXPORTS: &[&str] = &["std_rw_thread_end"];

/// std's exports that std's own code hands to the C library by their address on WebAssembly too:
/// the stdout writer's exit flush, which WASI's writer registers with wasi-libc's `exit`
/// (std/lang/hooks/out_wasi.velt `registerAtExit`), the end of a program the runtime ends by
/// itself (its executor's exit, a fatal error in its Rust). A function the module's table holds,
/// not a module export: not seeded, not reported, built by its `exportedAddress`.
const WASM_ADDRESS_EXPORTS: &[&str] = &["std_stdout_flush_at_exit"];

/// Is the export `c_name`, of the function `function`, one that std hands to C by its address
/// alone? That address keeps those a program uses, and the others may go. std's other exports
/// (velt.h's `velt_complete`) are called by name. A program's own export is too, whatever its name.
fn handed_by_address(function: &str, c_name: &str) -> bool {
    velt_common::std_modules::is_std(function) && c_name.starts_with("std_")
}

impl Cx<'_> {
    /// The function that the C library's allocator function `symbol` is in this program, where std
    /// defines it itself ([`C_HEAP`]).
    pub(super) fn own_c_heap(&mut self, symbol: &str) -> Option<crate::vir::FuncId> {
        // A library's start runs the program's own (std/lang/hooks/sched_library.velt).
        if self.library && symbol == "velt_main" {
            return Some(self.func(Work::Main));
        }
        if !C_HEAP.contains(&symbol) || !self.target.trim().ends_with("-threads") {
            return None;
        }
        let o = super::record::between();
        let i = (self.hir.c_exports().all(o).iter()).position(|e| e.name == symbol)?;
        Some(self.func(Work::CExport(i as u32)))
    }

    /// Queues the C function of every `@export` of the program.
    pub(super) fn seed_c_exports(&mut self) {
        let o = super::record::between();
        if self.hir.c_exports().is_empty() {
            return;
        }
        if self.target.trim().starts_with("wasm") {
            if super::host::js_host(&self.target) {
                for i in 0..self.hir.c_exports().all(o).len() {
                    let name = &self.hir.c_exports().all(o)[i].name;
                    if js_host_export(name) && name != "velt_flush" {
                        self.func(Work::CExport(i as u32));
                    }
                }
            }
            // Not among them: std's that its own code takes by address, whose `exportedAddress` builds
            // them (the executor's, `WASM_ADDRESS_EXPORTS`), and those seeded above for the glue.
            self.seed_module_exports();
            return;
        }
        // The executor in Velt's own exports wait until the program is known to run on it
        // (`Cx::drain`): one that doesn't leaves them out, as when std is loaded on demand.
        for i in 0..self.hir.c_exports().all(o).len() {
            // An export sema left unchecked: a std module the program doesn't load (a build by
            // units holds every module).
            if self
                .hir
                .unchecked()
                .contains(&self.hir.c_exports().all(o)[i].def)
            {
                continue;
            }
            let name = self.hir.c_exports().all(o)[i].name.as_str();
            if !name.starts_with(SCHED_EXPORTS)
                && !JS_HOST_EXPORTS.contains(&name)
                && !ADDRESS_EXPORTS.contains(&name)
            {
                self.func(Work::CExport(i as u32));
            }
        }
    }

    /// Queues the functions of a program for WebAssembly that are exports of its module, and reports
    /// those that can be none.
    fn seed_module_exports(&mut self) {
        let js_host = super::host::js_host(&self.target);
        let exports = self.hir.c_exports().all(super::record::between());
        for (i, e) in exports.iter().enumerate() {
            let of_std = e.name.starts_with(SCHED_EXPORTS)
                || js_host_export(&e.name)
                || WASM_ADDRESS_EXPORTS.contains(&e.name.as_str());
            if of_std {
                continue;
            }
            let why = match js_host {
                false => "a module for WASI has no C callers to link with",
                true if e.params.contains(&CTy::Struct) || e.ret == CTy::Struct => {
                    "JavaScript passes numbers, and no C struct"
                }
                true if e.name == MEMORY => "the module exports its memory by that name",
                true => {
                    self.func(Work::CExport(i as u32));
                    continue;
                }
            };
            self.c_clashes.push(velt_common::Diagnostic::error(
                format!("`@export(\"{}\")` has no WebAssembly form: {why}", e.name),
                e.span,
            ));
        }
    }

    /// Each way of writing stdout marks the thread (process.velt, stdoutWritten).
    /// Ask after lowering all callers. The writer itself is no evidence: even a
    /// silent program builds its entries for code in a prebuilt object.
    pub(super) fn seed_trap_flush(&mut self) {
        if !super::host::js_host(&self.target) {
            return;
        }
        let Some(mark) = self.std_hook_if_loaded(velt_common::std_hook!(stdout_written)) else {
            return;
        };
        if !self
            .work_map
            .keys()
            .any(|w| super::work_defs::work_def(w) == Some(mark))
        {
            return;
        }
        let exports = self.hir.c_exports().all(super::record::between());
        if let Some(i) = exports.iter().position(|e| e.name == "velt_flush") {
            self.func(Work::CExport(i as u32));
        }
    }

    /// Queues the executor in Velt's own exports (`seed_c_exports`).
    /// None in a program that calls std's prebuilt object, which has them for itself.
    pub(super) fn seed_sched_exports(&mut self) {
        if self.hir.calls_object() {
            return;
        }
        let o = super::record::between();
        for i in 0..self.hir.c_exports().all(o).len() {
            if self
                .hir
                .unchecked()
                .contains(&self.hir.c_exports().all(o)[i].def)
            {
                continue;
            }
            let name = self.hir.c_exports().all(o)[i].name.as_str();
            if name.starts_with(SCHED_EXPORTS)
                && !BY_ROLE_EXPORTS.contains(&name)
                && !HOST_LEAF_EXPORTS.contains(&name)
            {
                self.func(Work::CExport(i as u32));
            }
        }
    }

    /// The address of the C function of `Program::c_exports[index]` (`exportedAddress`).
    pub(super) fn c_export_address(&mut self, index: u32) -> Operand {
        let f = self.func(Work::CExport(index));
        Operand::Const(Const::Func(f), Ty::Ptr)
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The C function of `Program::c_exports[index]`.
    pub(super) fn build_c_export(cx: &'c mut Cx<'h>, index: u32) -> Function {
        let hir_prog = cx.hir;
        let e: &hir::CExport = hir_prog.c_export(index);
        let hir::Def::Fn(f) = hir_prog.def(e.def) else {
            super::ice("an exported function is not a `Def::Fn`")
        };
        let mut lw = FnLower::bare(cx, vec![]);
        lw.loc = None;
        // On wasm32 `usize` crosses as C's 32-bit `size_t`, as in a call through an address
        // (address_thunk.rs), and is widened for the call.
        let wasm32 = c_call::wasm32(&lw.cx.target);
        // JavaScript passes any number for a `bool`, where C has 0 or 1.
        let of_js = super::host::js_host(&lw.cx.target);
        // C structs by value: the target's convention places the parameters (c_export_struct.rs).
        let structs = e.params.contains(&CTy::Struct) || e.ret == CTy::Struct;
        let tys: Vec<_> = f.params.iter().map(|p| p.ty).collect();
        let layout = structs.then(|| lw.export_abi((&e.params, &tys), (e.ret, f.ret)));
        let params: Vec<Ty> = match &layout {
            Some(l) => l.params.clone(),
            None => (e.params.iter())
                .map(|t| match *t {
                    CTy::Bool if of_js => Ty::I32,
                    t => c_call::c_vir(t, wasm32),
                })
                .collect(),
        };
        // The function parameter a declared scalar parameter `k` is.
        let scalar_at = |k: usize| match layout.as_ref().map(|l| &l.arrives[k]) {
            Some(&Arrives::Scalar(i)) => i,
            Some(_) => super::ice("a struct parameter read as a scalar"),
            None => k,
        };
        // One HIR local per parameter, as the call's arguments read them: the value itself.
        // The parameters are the function's first locals.
        let locals: Vec<_> = params.iter().map(|&t| lw.new_local(t, None)).collect();
        if e.first {
            lw.on_first_thread(&e.name);
        }
        let mut info = vec![];
        let mut args = vec![];
        for (k, (ct, p)) in e.params.iter().zip(&f.params).enumerate() {
            let at = f.span;
            let read = |ty| hir::Expr {
                kind: E::Local(LocalId(k as u32), UseMode::Copy),
                ty,
                span: at,
            };
            if let CTy::Struct = ct {
                let how = layout.as_ref().map(|l| &l.arrives[k]);
                let how = how.unwrap_or_else(|| super::ice("a struct parameter without its C ABI"));
                let local = lw.export_struct_param(how, &locals, (p.ty, k, &e.name));
                info.push(LInfo::new(Some(local), p.ty, false, false, LState::Init));
                args.push(read(p.ty));
                continue;
            }
            let local = locals[scalar_at(k)];
            if let CTy::Ptr { nullable: false } = ct {
                let v = Operand::Copy(crate::vir::Place::local(local));
                lw.stop_if_null(v, &format!(
                    "C passed NULL for parameter {} of `{}`, a `Ptr<T>`: declare it `Ptr<T> | null`",
                    k + 1,
                    e.name
                ));
            }
            // A `usize`/`isize` C passed as a 32-bit word, widened for the call.
            let local = match c_call::narrow(*ct, wasm32) {
                true => {
                    let wide = lw.cx.ty(p.ty);
                    let v = Operand::Copy(crate::vir::Place::local(local));
                    match lw.rvalue_temp(wide, Rvalue::Cast(v, wide)) {
                        Operand::Copy(w) => w.local,
                        _ => super::ice("a widened argument is not a temporary"),
                    }
                }
                false => local,
            };
            let local = match ct {
                CTy::Bool if of_js => {
                    let v = Operand::Copy(crate::vir::Place::local(local));
                    let is = Rvalue::Binary(crate::vir::BinOp::Ne, v, super::cint(0, Ty::I32));
                    match lw.rvalue_temp(Ty::Bool, is) {
                        Operand::Copy(b) => b.local,
                        _ => super::ice("a tested argument is not a temporary"),
                    }
                }
                _ => local,
            };
            info.push(LInfo::new(Some(local), p.ty, false, false, LState::Init));
            args.push(read(p.ty));
        }
        lw.info = info;
        // A `@repr("transparent")` parameter: C passed its field, which the call's argument is
        // built around (`collect::c_sig`), in a local of the struct's own.
        for (k, p) in f.params.iter().enumerate() {
            if lw.cx.transparent_field(p.ty).is_none() {
                continue;
            }
            let field = Operand::Copy(crate::vir::Place::local(locals[scalar_at(k)]));
            let v = lw.wrap_transparent(field, p.ty);
            let vt = lw.cx.ty(p.ty);
            let own = lw.copy_to_temp(v, vt);
            lw.info[k] = LInfo::new(Some(own), p.ty, false, false, LState::Init);
        }
        let call = hir::Expr {
            kind: E::Call {
                callee: hir::Callee::Def(e.def, vec![]),
                args,
            },
            ty: f.ret,
            span: f.span,
        };
        lw.push_scope(super::ScopeKind::Block);
        // Around the call, the executor in Velt holds the tasks a C library's thread starts, so
        // the call's synchronous run comes first (sched.rs `sched_export_call`). Not for its own
        // exports, which are the executor's, nor for std's that start no tasks.
        let name = e.name.as_str();
        let held = !(name.starts_with(SCHED_EXPORTS)
            || UNHELD_EXPORTS.contains(&name)
            || LIBRARY_EXPORTS.contains(&name)
            || C_HEAP.contains(&name));
        if held {
            lw.sched_export_call(true);
        }
        let v = lw.expr(&call);
        // A `@repr("transparent")` result returns its field.
        let v = lw.unwrap_transparent(v, f.ret).0;
        let ret = layout
            .as_ref()
            .map_or(c_call::c_vir(e.ret, wasm32), |l| l.ret);
        let v = match ret {
            // A struct result: its words, or written through the caller's slot.
            _ if e.ret == CTy::Struct => {
                let l = layout
                    .as_ref()
                    .unwrap_or_else(|| super::ice("a struct result without its C ABI"));
                let slot = l.sret.then(|| locals[0]);
                lw.export_struct_result(v, f.ret, l, slot)
            }
            Ty::Unit => unit(),
            _ if c_call::narrow(e.ret, wasm32) => lw.rvalue_temp(ret, Rvalue::Cast(v, ret)),
            _ => lw.rvalue_temp(ret, Rvalue::Use(v)),
        };
        if held {
            lw.sched_export_call(false);
        }
        lw.terminate(Terminator::Return(v));
        lw.scopes.clear();
        let name = e.name.clone();
        let mut func = lw.finish(name, params, ret);
        func.linkage = Linkage::Export;
        func.stops_unwind = true;
        func.called_by_name = !handed_by_address(&f.name, &e.name);
        func.c_abi = layout.map(|l| l.abi);
        func
    }
}

impl FnLower<'_, '_> {
    /// The start of the C function `name` that may use module state (`{ thread: "first" }`): a
    /// call on another thread, or while a library does not run, stops the program.
    fn on_first_thread(&mut self, name: &str) {
        if self.cx.library {
            let runs = hooks::library_runs(self).emit(self).op();
            self.stop_unless(runs, &format!(
                "C called `{name}` before `velt_start` or after `velt_end`: it uses the library's state (`thread: \"first\"`)"
            ));
        }
        let here = hooks::on_program_thread(self).emit(self).op();
        self.stop_unless(here, &format!(
            "C called `{name}` on another thread than the program's first: it was exported with `thread: \"first\"`"
        ));
    }

    /// Stops the program with `message` unless `ok`.
    fn stop_unless(&mut self, ok: Operand, message: &str) {
        let (on, stop) = (self.new_block(), self.new_block());
        self.branch(ok, on, stop);
        self.switch_to(stop);
        self.panic_msg(message);
        self.switch_to(on);
    }
}
