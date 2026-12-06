//! Prebuilt hook modules (#1728, #2196): an on-demand hook module whose `prebuilt` entries take
//! and return only numbers, `bool`s and strings is compiled once, with everything it reaches,
//! into one object of the build cache (`veltc` `driver/prebuilt`). Where a build finds that
//! object, sema checks a `hookCall` of such an entry as a call of the declared function
//! [`symbol`] (`velt_sema` `lazy_std/hook_stubs.rs`), as it checked the `velt_rt_*` extern the
//! hook replaced, and a `lowered` entry its constructs demand is declared the same way, which
//! lowering's builder then calls (`velt_vir` `hook_calls.rs`): the module is not loaded,
//! checked, lowered or optimized, and the link adds the object. Where it doesn't, the build
//! loads the module as for any other hook.
//!
//! Only numbers, `bool`s and strings cross, so nothing a program decides (which types are
//! counted, how a `u8[]` is laid out, which parameters are `noalias`) reaches the object's code:
//! its key names the std sources it was compiled from, the compiler and the target, never a
//! program.
//!
//! How each value crosses, the convention of the runtime's string externs (rt_abi.md "Strings"):
//! - a number type (`i8` … `u64`, `isize`, `usize`, `f32`, `f64`): by value, as that integer or
//!   float type;
//! - a `bool`: by value, as both backends pass it, a zero-extended byte (as a `u8`);
//! - a `&string` parameter: the address of the caller's string value (24 bytes), borrowed for
//!   the call: the callee neither keeps nor releases it;
//! - a `string` result: through a trailing out-pointer to 24 bytes the caller provides, which
//!   the callee fills with a string the caller then owns (and releases);
//! - a `void` or `never` result: none (a `never` entry point does not return).
//!
//! Anything else (a string by value or moved, arrays, classes, type parameters, `async`,
//! `throws`) is refused when the table is compiled: [`scalar`].
//!
//! **State.** The object keeps no state a program shares: a copy in the object would split it in
//! two. A module may keep state of its own there (module `ThreadLocal`s and static atomics) only
//! in its [`private`] modules: std modules that nothing outside them imports, so that a program
//! that loads none of them has the object's copy alone. Sema calls the object only for a program
//! that loads none of them (`velt_sema` `lazy_std/hook_stubs.rs` `declared`); a program that
//! does (the core's own white-box tests) loads the module as without the object.
//!
//! A module's [`thread_shared`] modules may be imported by other std code: the object uses their
//! thread-local values, but under the symbols the program's own code uses for them (each names
//! the constant, its type and its starting word), so a program that loads them too has one value
//! per thread, as without the object, compiled from the same files (the object's key names their
//! hashes). Only thread-local values: their static atomics would be copies, and stay refused.
//!
//! **One object, several modules.** Modules whose hooks share state are served by one object,
//! named by its first module ([`object_of`]): on WebAssembly the executor in Velt's modules and
//! module_blocks.velt ([`EXECUTOR`]), which WebAssembly builds link instead of those modules'
//! own objects ([`for_target`]); they link every other module's object as native builds do.
//! Its private modules are imported by std modules outside them too (`AbortSignal`'s, the
//! sockets', child processes'): a program that loads one loads the executor with it, and calls
//! none of the object (`velt_sema` `lazy_std/hook_stubs.rs`: such a module loads before any hook
//! is declared).
//!
//! Std's process statics (a `process_static` entry, #2779) are the exception to the first rule:
//! the program defines their words, and hands the runtime the address of the one it reads
//! (`velt_vir` `static_atomic.rs`), so the program's word is the one the runtime bumps. An object
//! reaching one keeps no copy: it imports the program's word under [`static_symbol`], and its
//! manifest lists each (`static` lines), which a program linking it defines where its own code
//! reaches none (veltc `std_cache/prebuilt.rs`).
//!
//! **Calls out.** State that belongs to the program, such as the buffers of stdout and stderr,
//! stays in the program: an object reaches it only through the hooks of [`calls_out`], which its
//! world declares instead of compiling (`veltc` `prebuilt_object.rs`), so the object holds a
//! call of the hook's symbol and the program that links it defines that function, exported. An
//! object may call nothing else outside itself but the runtime.

use super::{Hook, BLOCKS_MODULE_ENTRY, HOOKS};
use crate::hook_sig::{FnSig, Mode, Sig, T};

/// What every prebuilt hook's symbol starts with.
pub const PREFIX: &str = "velt_hook_";

/// The symbol of hook `h`'s entry point in its module's object: `velt_hook_<entry name>`.
pub fn symbol(h: &Hook) -> String {
    format!("{PREFIX}{}", h.name)
}

/// The symbol of process static `h`'s word (module docs, "State"), which every program exports
/// and objects import: `velt_process_<entry name>`.
pub fn static_symbol(h: &Hook) -> String {
    format!("{STATIC_PREFIX}{}", h.name)
}

/// What every process static's symbol starts with ([`static_symbol`]).
const STATIC_PREFIX: &str = "velt_process_";

/// The index in [`HOOKS`] of the process static whose word's symbol is `symbol`.
pub fn of_static_symbol(symbol: &str) -> Option<usize> {
    let name = symbol.strip_prefix(STATIC_PREFIX)?;
    (HOOKS.iter()).position(|h| matches!(h.sig, Sig::ProcessStatic) && h.name == name)
}

/// The process static whose qualified name is `qualified` (a module constant), if it is one.
pub fn process_static(qualified: &str) -> Option<&'static Hook> {
    (HOOKS.iter()).find(|h| matches!(h.sig, Sig::ProcessStatic) && h.qualified() == qualified)
}

/// The process statics only the executor's object shares with the program, on WebAssembly
/// ([`EXECUTOR`]): `performance.now()`'s origin, which its timers count from, the environment's
/// lock and own-variable bits, which its debug switches read with, and the off-task hub's link.
/// Natively each is an ordinary static atomic of the program's, under no symbol.
const WASM_STATICS: &[&str] = &["clock_origin", "env_lock", "env_own", "share_off_link"];

/// Is process static `h` the program's word under its symbol ([`static_symbol`]) in a build for
/// WebAssembly (`wasm`) or not: every one on WebAssembly, natively those the runtime or a native
/// object reads ([`WASM_STATICS`] aren't).
pub fn shares_static(h: &Hook, wasm: bool) -> bool {
    wasm || !WASM_STATICS.contains(&h.name)
}

/// The index in [`HOOKS`] of the prebuilt hook whose entry point is `symbol`.
pub fn of_symbol(symbol: &str) -> Option<usize> {
    let name = symbol.strip_prefix(PREFIX)?;
    HOOKS.iter().position(|h| h.prebuilt && h.name == name)
}

/// Per prebuilt module (its table entry): the std modules whose state its object keeps as its own
/// (module docs, "State"), the module itself among them. Each is imported only by the others of
/// its list and by tests (`veltc`'s `prebuilt_private_modules` test).
const PRIVATE: &[(&str, &[&str])] = &[
    (
        "lang_hooks_weak",
        &[
            "std/lang/hooks/weak",
            "std/lang/hooks/weak_graph",
            "std/lang/hooks/weak_maps",
            // Not weak_mem.velt nor its C calls (`#weak-os`): they keep no state (the lock they
            // take is at an address the core passes), and function properties (fn_props_*.velt)
            // read words with them too.
            "std/lang/hooks/weak_records",
            "std/lang/hooks/weak_refs",
            "std/lang/hooks/weak_trial",
        ],
    ),
    // `console.log`'s line breaking (#3508): the custom inspect pieces of the value being printed,
    // which lowering reports and the layout reads through the hooks alone, and the layout kept
    // for the next value (#3986).
    (
        "lang_hooks_inspect_layout_text",
        &[
            "std/lang/hooks/inspect_layout_text",
            "std/lang/hooks/inspect_layout_atoms",
            "std/lang/hooks/inspect_layout_cache",
        ],
    ),
    // The blocks of module state and their table (#2196 9c): the executor's module lock
    // (sched_module.velt) and lowering reach them through the hooks alone.
    (
        "lang_hooks_module_blocks",
        &["std/lang/hooks/module_blocks"],
    ),
    // The executor in Velt on WebAssembly (#3905, [`GROUPS`]): its tasks, timers, wakers and
    // lock, which programs reach through its hooks alone. A std module outside the list that
    // imports one of them (abort signals, the sockets, child processes) is loaded only with the
    // executor itself: a program that loads one calls no entry point of the object
    // (`velt_sema` `lazy_std/hook_stubs.rs`).
    (
        "lang_hooks_sched",
        &[
            "std/lang/hooks/module_blocks",
            "std/lang/hooks/mutex_held",
            "std/lang/hooks/host_wait",
            "std/lang/hooks/program_thread",
            "std/lang/hooks/sched",
            "std/lang/hooks/sched_all",
            "std/lang/hooks/sched_all_drop",
            "std/lang/hooks/sched_all_step",
            "std/lang/hooks/sched_blocking",
            "std/lang/hooks/sched_budget",
            "std/lang/hooks/sched_cells",
            "std/lang/hooks/sched_debug",
            "std/lang/hooks/sched_end",
            "std/lang/hooks/sched_exit",
            "std/lang/hooks/sched_fire",
            "std/lang/hooks/sched_foreign",
            "std/lang/hooks/sched_foreign_timer",
            "std/lang/hooks/sched_fut_root",
            "std/lang/hooks/sched_gather",
            "std/lang/hooks/sched_host",
            "std/lang/hooks/sched_id",
            "std/lang/hooks/sched_io",
            "std/lang/hooks/sched_io_table",
            "std/lang/hooks/sched_io_wait",
            "std/lang/hooks/sched_io_write",
            "std/lang/hooks/sched_join",
            "std/lang/hooks/sched_join_dead",
            "std/lang/hooks/sched_latch",
            "std/lang/hooks/sched_lock",
            "std/lang/hooks/sched_loop",
            "std/lang/hooks/sched_main_end",
            "std/lang/hooks/sched_make",
            "std/lang/hooks/sched_mem",
            "std/lang/hooks/sched_micro",
            "std/lang/hooks/sched_module",
            "std/lang/hooks/sched_monitor",
            "std/lang/hooks/sched_monitor_lazy",
            "std/lang/hooks/sched_node",
            "std/lang/hooks/sched_node_await",
            "std/lang/hooks/sched_node_catch",
            "std/lang/hooks/sched_node_done",
            "std/lang/hooks/sched_node_drop",
            "std/lang/hooks/sched_node_ext",
            "std/lang/hooks/sched_node_handed",
            "std/lang/hooks/sched_node_loc",
            "std/lang/hooks/sched_node_lost",
            "std/lang/hooks/sched_node_report",
            "std/lang/hooks/sched_node_transfer",
            "std/lang/hooks/sched_node_wake",
            "std/lang/hooks/sched_node_woken",
            "std/lang/hooks/sched_order",
            "std/lang/hooks/sched_order_alive",
            "std/lang/hooks/sched_order_give",
            "std/lang/hooks/sched_order_list",
            "std/lang/hooks/sched_order_move",
            "std/lang/hooks/sched_order_pass",
            "std/lang/hooks/sched_order_wait",
            "std/lang/hooks/sched_park",
            "std/lang/hooks/sched_peek",
            "std/lang/hooks/sched_queue",
            "std/lang/hooks/sched_race",
            "std/lang/hooks/sched_read",
            "std/lang/hooks/sched_relax",
            "std/lang/hooks/sched_run",
            "std/lang/hooks/sched_run_done",
            "std/lang/hooks/sched_share",
            "std/lang/hooks/sched_share_alias",
            "std/lang/hooks/sched_share_away",
            "std/lang/hooks/sched_share_drive",
            "std/lang/hooks/sched_share_drop",
            "std/lang/hooks/sched_share_hand",
            "std/lang/hooks/sched_share_leaf",
            "std/lang/hooks/sched_share_listed",
            "std/lang/hooks/sched_share_settle",
            "std/lang/hooks/sched_share_sweep",
            "std/lang/hooks/sched_share_wait",
            "std/lang/hooks/sched_share_watch",
            "std/lang/hooks/sched_signal",
            "std/lang/hooks/sched_signal_none",
            "std/lang/hooks/sched_sleep",
            "std/lang/hooks/sched_sleep_carry",
            "std/lang/hooks/sched_sleep_forget",
            "std/lang/hooks/sched_sleep_move",
            "std/lang/hooks/sched_sleep_rule",
            "std/lang/hooks/sched_spawn",
            "std/lang/hooks/sched_spin",
            "std/lang/hooks/sched_spread",
            "std/lang/hooks/sched_stats",
            "std/lang/hooks/sched_take",
            "std/lang/hooks/sched_task",
            "std/lang/hooks/sched_task_lost",
            "std/lang/hooks/sched_tick",
            "std/lang/hooks/sched_timers",
            "std/lang/hooks/sched_turn_ack",
            "std/lang/hooks/sched_turn_fresh",
            "std/lang/hooks/sched_turn_order",
            "std/lang/hooks/sched_turn_transit",
            "std/lang/hooks/sched_turn_work",
            "std/lang/hooks/sched_wake",
            "std/lang/hooks/sched_wake_away",
            "std/lang/hooks/sched_wake_pause",
            "std/lang/hooks/sched_workers",
            "std/lang/hooks/sched_yield",
            "std/lang/hooks/sched_yield_list",
            "std/lang/hooks/sched_yield_turn",
        ],
    ),
    // The command-line arguments, read once and kept (#2196): `argList` reaches them by role.
    ("lang_hooks_process_argv", &["std/lang/hooks/process_argv"]),
    // std's writer of stdout and stderr (#2196): its buffers, its lock and its counts, which the
    // program reaches through its entries alone (std/lang/hooks/out_hooked.velt).
    (
        "lang_hooks_out_native",
        &[
            "std/lang/hooks/out_native",
            "std/lang/hooks/stdout_buffer",
            "std/lang/hooks/stdout_shared",
            "std/lang/hooks/stdout_block",
            "std/lang/hooks/stdout_lock",
            "std/lang/hooks/out_atexit",
            "std/lang/hooks/out_posix",
            "std/lang/hooks/out_darwin",
            "std/lang/hooks/out_linux",
            "std/lang/hooks/out_win32",
            "std/lang/hooks/out_exit_win32",
        ],
    ),
    // A `Mutex`'s waiting: the parked threads' table, and on Windows the constant words a sleep
    // compares with; an `RwLock`'s reads, writes and read mode, whose writers' lock parks there
    // too, with every thread's reader slots and the key or index whose call gives a thread's back
    // when it ends (#2196 C3, #4086).
    (
        "lang_hooks_mutex_slow",
        &[
            "std/lang/hooks/mutex_slow",
            "std/lang/hooks/park_table",
            "std/lang/hooks/word_wait_win32",
            "std/lang/hooks/rw_lock",
            "std/lang/hooks/rw_read",
            "std/lang/hooks/rw_write",
            "std/lang/hooks/rw_reader",
            "std/lang/hooks/rw_end",
            "std/lang/hooks/read_mode",
            "std/lang/hooks/thread_end_darwin",
            "std/lang/hooks/thread_end_linux",
            "std/lang/hooks/thread_end_win32",
        ],
    ),
];

/// Per prebuilt module (its table entry): the std modules whose thread-local values its object
/// uses as the program's (module docs, "State"), which other std code may import.
const THREAD_SHARED: &[(&str, &[&str])] = &[
    // `charCodeAt`'s translation (#2816): the per-thread cache of the last translations, an entry
    // valid under `STR_EPOCH` alone (rt_abi.md "Breadcrumbs").
    ("lang_string_positions", &["std/lang/string/positions"]),
    // The executor on WebAssembly prints, translates string positions and reads the clock as the
    // program does: the console's per-thread marks, the translation cache, WASI's clock buffer;
    // the thread's record of `RwLock` readers, which the executor reads too (a pool thread
    // gives it back at its end, sched_blocking.velt); and the end of a panic's mark of a thread
    // already ending the process (panic.velt `EXITING`), as the program's own panics read it.
    (
        EXECUTOR,
        &[
            "std/lang/hooks/clock_wasi",
            "std/lang/hooks/panic",
            "std/lang/hooks/process",
            "std/lang/hooks/rw_self",
            "std/lang/string/positions",
        ],
    ),
    // A `Mutex`'s waiting on Linux and an `RwLock`'s waiting writers and readers everywhere read
    // the clock (`#clock`): the thread's buffer for it; and each thread's record of `RwLock`
    // readers, which the executor and the blocking pool read.
    (
        "lang_hooks_mutex_slow",
        &[
            "std/lang/hooks/clock_darwin",
            "std/lang/hooks/clock_linux",
            "std/lang/hooks/clock_win32",
            "std/lang/hooks/rw_self",
        ],
    ),
];

/// Per object: the facts of a program its code reads (`stdUsed(name)`, which lowering answers
/// from the `noteStdUse(name)` the program reaches) that code outside its modules notes. The
/// object is compiled once for every program, so its world notes them all: a guard turned on
/// takes the general path, right for any program (the executor's Node timer order, empty in a
/// program without Node timers). A fact its own modules note needs no entry: the object reaches
/// them.
const FACTS_ON: &[(&str, &[&str])] = &[
    // std/prelude/timers.velt and std/task/signal_timeout.velt note it.
    (EXECUTOR, &["nodeTimers"]),
];

/// The facts object `object` is compiled with on ([`FACTS_ON`]): none for most.
pub fn facts_on(object: &str) -> &'static [&'static str] {
    (FACTS_ON.iter())
        .find(|(m, _)| *m == object)
        .map_or(&[], |(_, list)| list)
}

/// The modules whose thread-local values the object of prebuilt module `module_entry` uses as the
/// program's (module docs, "State"): none for most.
pub fn thread_shared(module_entry: &str) -> &'static [&'static str] {
    (THREAD_SHARED.iter())
        .find(|(m, _)| *m == module_entry)
        .map_or(&[], |(_, list)| list)
}

/// The hooks an object may call in the program that links it (module docs, "Calls out"): the
/// writer of stdout and stderr (#2196), whose buffers are the program's state, which the number
/// writers, the allocator's and the panics' reports reach; and the end of a panic, whose mark of
/// a thread that is already ending the process is the program's. Each is a lowered hook no
/// construct lists, of a module every program loads, so every program defines it.
const CALLS_OUT: &[&str] = &["write_str", "write_byte", "flush_for_exit", "panic_exit"];

/// The hooks of [`CALLS_OUT`]: in an object's world each is a declaration, called under the
/// hook's own symbol (`velt_vir` `mangle` of [`Hook::qualified`]), which every program that links
/// an object defines and exports.
pub fn calls_out() -> impl Iterator<Item = &'static Hook> {
    HOOKS.iter().filter(|h| CALLS_OUT.contains(&h.name))
}

/// The private modules of prebuilt module `module_entry` (module docs, "State"): none for a module
/// without state of its own.
pub fn private(module_entry: &str) -> &'static [&'static str] {
    (PRIVATE.iter())
        .find(|(m, _)| *m == module_entry)
        .map_or(&[], |(_, list)| list)
}

/// The prebuilt hooks of the module of table entry `module_entry`, with their indices.
pub fn of_module(module_entry: &str) -> impl Iterator<Item = (usize, &'static Hook)> + '_ {
    (HOOKS.iter().enumerate()).filter(move |(_, h)| h.prebuilt && h.module_entry == module_entry)
}

/// The modules of the executor in Velt, whose hooks one object serves on WebAssembly
/// ([`EXECUTOR`]): they share its state.
const EXECUTOR_MODULES: &[&str] = &[
    "lang_hooks_sched",
    "lang_hooks_program_thread",
    "lang_hooks_sched_all",
    "lang_hooks_sched_cells",
    "lang_hooks_sched_node_report",
    "lang_hooks_sched_node_transfer",
    "lang_hooks_sched_race",
    "lang_hooks_sched_share",
    "lang_hooks_sched_share_alias",
    "lang_hooks_sched_spawn",
    "lang_hooks_sched_yield",
];

/// The object of the executor in Velt, named by its first module: on WebAssembly it serves the
/// hooks of [`EXECUTOR_MODULES`] and of module_blocks.velt ([`BLOCKS_MODULE_ENTRY`]), whose
/// blocks the executor reaches through its hooks and `velt_main` drops at its end, so that a
/// program has one copy of both. Native builds link no object of it ([`for_target`]): a program
/// compiles the executor, and links module_blocks.velt's object of its own.
pub const EXECUTOR: &str = "lang_hooks_sched";

/// The modules of the executor on a JS host only (wasm32-unknown-unknown): the turns the host
/// drives (sched_host.velt). On a JS host the executor's object serves their hooks too, and keeps
/// their C functions the glue calls ([`kept_exports`]); on WASI, whose world can't compile them
/// (their host functions are the glue's), it serves none, and nothing calls them there.
pub const HOST_MODULES: &[&str] = &["lang_hooks_sched_host"];

/// The object that serves the prebuilt hooks of module `module_entry` in a build for
/// WebAssembly (`wasm`) or not: the executor's for its modules on WebAssembly ([`EXECUTOR`]),
/// else the module's own.
pub fn object_of(module_entry: &'static str, wasm: bool) -> &'static str {
    let executor = EXECUTOR_MODULES.contains(&module_entry)
        || HOST_MODULES.contains(&module_entry)
        || module_entry == BLOCKS_MODULE_ENTRY;
    match wasm && executor {
        true => EXECUTOR,
        false => module_entry,
    }
}

/// The prebuilt hooks object `object` serves in a build for WebAssembly (`wasm`) or not, for a
/// JS host (`host`, wasm32-unknown-unknown) or not ([`object_of`], [`HOST_MODULES`]), with their
/// indices.
pub fn of_object(
    object: &str,
    wasm: bool,
    host: bool,
) -> impl Iterator<Item = (usize, &'static Hook)> + '_ {
    (HOOKS.iter().enumerate()).filter(move |(_, h)| {
        h.prebuilt
            && object_of(h.module_entry, wasm) == object
            && (host || !HOST_MODULES.contains(&h.module_entry))
    })
}

/// The C functions (`@export`) of object `object` in a build for a JS host (`host`) or not that
/// stay exported: the glue calls them by name (velt_link `wasm.rs` exports them), so the object
/// defines them for the program. Every other function of an object is its own.
pub fn kept_exports(object: &str, host: bool) -> &'static [&'static str] {
    match host && object == EXECUTOR {
        true => &["velt_turn", "velt_settle"],
        false => &[],
    }
}

/// Whether builds for WebAssembly (`wasm`) or not, for a JS host (`host`, wasm32-unknown-unknown)
/// or not, link object `object`: every object but those of the executor's modules, whose state a
/// program shares with its own code natively; on WebAssembly the executor's one object
/// ([`EXECUTOR`]) instead, which serves module_blocks.velt and the JS host's modules too
/// ([`object_of`]), none of [`NATIVE_ONLY`]'s, and on a JS host none of [`C_CALLERS`]'.
pub fn for_target(object: &str, wasm: bool, host: bool) -> bool {
    match wasm {
        true => {
            object == EXECUTOR
                || !EXECUTOR_MODULES.contains(&object)
                    && !HOST_MODULES.contains(&object)
                    && object != BLOCKS_MODULE_ENTRY
                    && !NATIVE_ONLY.contains(&object)
                    && !(host && C_CALLERS.contains(&object))
        }
        false => !EXECUTOR_MODULES.contains(&object) && !HOST_MODULES.contains(&object),
    }
}

/// The objects no WebAssembly build links, whose programs load the modules instead, as before:
/// - std's native writer (WebAssembly's is out_rt.velt; this one's `@export`s have no
///   WebAssembly form);
/// - a `Mutex`'s waiting, whose code reaches WASI's clock buffer, a thread-local value of a
///   module the program loads too (its copy would be state of its own).
const NATIVE_ONLY: &[&str] = &["lang_hooks_out_native", "lang_hooks_mutex_slow"];

/// The objects that call C functions (weak references' `calloc` and `sched_yield`): no JS host
/// build links them, as it has no C library; nothing there reaches their hooks.
const C_CALLERS: &[&str] = &["lang_hooks_weak"];

/// Can a hook of signature `sig` be prebuilt: a function, neither generic, `async` nor
/// throwing, whose parameters are numbers and `bool`s (by value) and `&string`s, and whose
/// result is a number, a `bool`, a `string`, `void` or `never` (module docs)?
pub const fn scalar(sig: &Sig) -> bool {
    let Sig::Fn(f) = sig else {
        return false;
    };
    scalar_params(f) && (number(&f.ret) || matches!(f.ret, T::Str | T::Void | T::Never))
}

/// [`scalar`] whatever the result.
const fn scalar_params(f: &FnSig) -> bool {
    if f.generics != 0 || f.is_async || f.throws.is_some() {
        return false;
    }
    let mut i = 0;
    while i < f.params.len() {
        let p = &f.params[i];
        let ok = match p.mode {
            Mode::Value => number(&p.ty),
            Mode::Borrow => matches!(p.ty, T::Str),
            Mode::BorrowMut | Mode::Owned => false,
        };
        if !ok {
            return false;
        }
        i += 1;
    }
    true
}

/// Is `t` a number type or `bool`, which cross by value?
const fn number(t: &T) -> bool {
    matches!(
        t,
        T::Bool
            | T::I8
            | T::I16
            | T::I32
            | T::I64
            | T::ISize
            | T::U8
            | T::U16
            | T::U32
            | T::U64
            | T::USize
            | T::F32
            | T::F64
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook_sig::{FnSig, Param};

    fn sig(params: &[Param], ret: T) -> Sig {
        let params: &'static [Param] = Vec::leak(params.to_vec());
        Sig::Fn(FnSig {
            generics: 0,
            params,
            ret,
            throws: None,
            is_async: false,
        })
    }

    const fn value(ty: T) -> Param {
        Param {
            mode: Mode::Value,
            ty,
        }
    }

    const fn borrow(ty: T) -> Param {
        Param {
            mode: Mode::Borrow,
            ty,
        }
    }

    #[test]
    fn numbers_and_borrowed_strings_cross() {
        assert!(scalar(&sig(&[value(T::F64), value(T::I64)], T::Str)));
        assert!(scalar(&sig(
            &[borrow(T::Str), value(T::USize), value(T::USize)],
            T::F64
        )));
        assert!(scalar(&sig(&[], T::Void)));
        assert!(scalar(&sig(&[value(T::U8)], T::I32)));
        assert!(scalar(&sig(&[value(T::Bool), value(T::U32)], T::Bool)));
        // An entry point that doesn't return (the executor's exit).
        assert!(scalar(&sig(&[value(T::I32)], T::Never)));
    }

    /// Anything a program's facts could change the layout or ownership of is refused: the
    /// object would otherwise depend on the program that called it.
    #[test]
    fn anything_else_is_refused() {
        const BYTES: T = T::Array(&T::U8);
        let refused = [
            sig(&[value(T::Str)], T::Str),
            sig(
                &[Param {
                    mode: Mode::Owned,
                    ty: T::Str,
                }],
                T::Str,
            ),
            sig(
                &[Param {
                    mode: Mode::BorrowMut,
                    ty: T::Str,
                }],
                T::Void,
            ),
            sig(&[borrow(BYTES)], T::Str),
            sig(&[value(T::F64)], BYTES),
            sig(&[value(T::Param(0))], T::Str),
            sig(&[value(T::F64)], T::OrNull(&T::Str)),
            Sig::Class,
            Sig::Decorator,
            Sig::ProcessStatic,
            Sig::TypeKind,
        ];
        for s in refused {
            assert!(!scalar(&s), "{s}");
        }
        let generic = Sig::Fn(FnSig {
            generics: 1,
            params: &[],
            ret: T::Str,
            throws: None,
            is_async: false,
        });
        let throwing = Sig::Fn(FnSig {
            generics: 0,
            params: &[],
            ret: T::Str,
            throws: Some(T::Str),
            is_async: false,
        });
        let is_async = Sig::Fn(FnSig {
            generics: 0,
            params: &[],
            ret: T::Str,
            throws: None,
            is_async: true,
        });
        for s in [generic, throwing, is_async] {
            assert!(!scalar(&s), "{s}");
        }
    }

    /// Every prebuilt entry passes, its symbol finds it again, and its module is one that
    /// programs load only on demand (a module the prelude loads has nothing to save; the
    /// executor's are the loader's executor modules, `velt_loader` `more.rs`).
    #[test]
    fn the_table_s_prebuilt_entries() {
        for (i, h) in HOOKS.iter().enumerate().filter(|(_, h)| h.prebuilt) {
            assert!(scalar(&h.sig), "{}", h.name);
            assert_eq!(of_symbol(&symbol(h)), Some(i));
            assert!(
                super::super::ON_DEMAND_MODULES.contains(&h.module().as_str())
                    || object_of(h.module_entry, true) == EXECUTOR,
                "{}: {} is not loaded on demand",
                h.name,
                h.module()
            );
        }
        assert_eq!(of_symbol("velt_hook_f64_to_string"), None);
    }

    /// Each hook an object may call out to crosses as a prebuilt hook's entry does (the end of a
    /// panic, which never returns, gives back nothing, as `void`), is no prebuilt hook itself, and
    /// is live in every program that loads its module: lowered, listed by no construct (`velt_sema`
    /// `live_roots.rs` `seed_hooks`).
    #[test]
    fn calls_out_are_always_live_hooks_that_cross() {
        assert_eq!(calls_out().count(), CALLS_OUT.len(), "{CALLS_OUT:?}");
        for h in calls_out() {
            let ends = matches!(&h.sig, Sig::Fn(f) if f.ret == T::Never && scalar_params(f));
            assert!(scalar(&h.sig) || ends, "{}", h.name);
            assert!(
                !h.prebuilt && h.lowered && h.constructs.is_empty(),
                "{}",
                h.name
            );
            assert!(
                !super::super::ON_DEMAND_MODULES.contains(&h.module().as_str()),
                "{}: {} is loaded on demand",
                h.name,
                h.module()
            );
        }
    }

    /// On WebAssembly one object serves the executor's modules and module_blocks.velt; natively
    /// module_blocks.velt has its own and the executor's modules have none. Every hook of the
    /// executor's modules is in the object.
    #[test]
    fn the_executor_is_one_object_on_webassembly_only() {
        let spawn = "lang_hooks_sched_spawn";
        assert_eq!(object_of(spawn, true), EXECUTOR);
        assert_eq!(object_of(BLOCKS_MODULE_ENTRY, true), EXECUTOR);
        assert_eq!(object_of(BLOCKS_MODULE_ENTRY, false), BLOCKS_MODULE_ENTRY);
        assert_eq!(object_of(spawn, false), spawn);
        assert!(for_target(EXECUTOR, true, false) && !for_target(EXECUTOR, false, false));
        assert!(!for_target(spawn, false, false) && !for_target(spawn, true, false));
        assert!(for_target(BLOCKS_MODULE_ENTRY, false, false) && !for_target(BLOCKS_MODULE_ENTRY, true, false));
        // Any other module's object is linked on both, its own.
        let argv = "lang_hooks_process_argv";
        assert!(for_target(argv, false, false) && for_target(argv, true, false));
        assert!(for_target(argv, true, true));
        for m in C_CALLERS {
            assert!(for_target(m, true, false) && !for_target(m, true, true), "{m}");
        }
        assert_eq!(object_of(argv, true), argv);
        for m in NATIVE_ONLY {
            assert!(for_target(m, false, false) && !for_target(m, true, false), "{m}");
        }
        assert!(
            of_object(EXECUTOR, true, false).any(|(_, h)| h.module_entry == BLOCKS_MODULE_ENTRY)
        );
        assert!(of_object(EXECUTOR, true, false).any(|(_, h)| h.module_entry == spawn));
        assert!(of_object(EXECUTOR, false, false).all(|(_, h)| h.module_entry == EXECUTOR));
        for h in HOOKS
            .iter()
            .filter(|h| EXECUTOR_MODULES.contains(&h.module_entry))
        {
            assert!(h.prebuilt, "{}", h.name);
        }
    }

    /// On a JS host the executor's object also serves the turns the host drives (sched_host.velt)
    /// and keeps the C functions the glue calls; on WASI it serves none of them; natively no
    /// object serves them.
    #[test]
    fn the_js_host_s_turns_are_in_the_executor_s_object_on_a_js_host_only() {
        let host = HOST_MODULES[0];
        assert_eq!(object_of(host, true), EXECUTOR);
        assert!(!for_target(host, false, false) && !for_target(host, true, false));
        assert!(of_object(EXECUTOR, true, true).any(|(_, h)| h.module_entry == host));
        assert!(of_object(EXECUTOR, true, false).all(|(_, h)| h.module_entry != host));
        assert!(of_object(host, false, false).next().is_none());
        assert_eq!(kept_exports(EXECUTOR, true), ["velt_turn", "velt_settle"]);
        assert!(kept_exports(EXECUTOR, false).is_empty());
        for h in HOOKS
            .iter()
            .filter(|h| HOST_MODULES.contains(&h.module_entry))
        {
            assert!(h.prebuilt, "{}", h.name);
        }
    }
    /// Every fact an object's code reads (`stdUsed("name")` in its private modules) is noted
    /// there too (`noteStdUse("name")`) or on in its world ([`facts_on`]): an object compiled
    /// with a fact off would leave out the path of the programs that note it (a Node timer never
    /// firing in the executor's object).
    #[test]
    fn an_object_is_compiled_with_every_fact_it_reads() {
        let std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        // The names of `call("name")` in code (not in comments, which name them too).
        let names = |src: &str, call: &str| -> Vec<String> {
            let open = format!("{call}(\"");
            let code = (src.lines()).filter(|l| {
                let l = l.trim_start();
                !(l.starts_with("//") || l.starts_with('*') || l.starts_with("/*"))
            });
            code.flat_map(|l| l.split(open.as_str()).skip(1))
                .filter_map(|rest| rest.split('"').next().map(str::to_string))
                .collect()
        };
        for (object, modules) in PRIVATE {
            let (mut read, mut noted) = (vec![], vec![]);
            for m in *modules {
                let path = std.join(format!("{}.velt", m.trim_start_matches("std/")));
                let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{m}: {e}"));
                read.extend(names(&src, "stdUsed"));
                noted.extend(names(&src, "noteStdUse"));
            }
            for fact in read {
                let on = noted.contains(&fact) || facts_on(object).contains(&fact.as_str());
                assert!(
                    on,
                    "{object} reads `stdUsed(\"{fact}\")`, on in no world of it"
                );
            }
        }
        assert!(facts_on(EXECUTOR).contains(&"nodeTimers"));
    }

    /// A module's private list names the module itself, and only modules of prebuilt hooks.
    #[test]
    fn private_modules_name_their_module() {
        for (entry, list) in PRIVATE {
            let (_, h) = of_module(entry).next().expect("a prebuilt module");
            assert!(list.contains(&h.module().as_str()), "{entry}");
        }
    }

    /// Each process static has a symbol of its own that leads back to it, named by its
    /// qualified name; no other hook has one.
    #[test]
    fn process_statics_have_symbols() {
        let epoch = process_static("std/lang/hooks/process_statics::STR_EPOCH").expect("STR_EPOCH");
        assert_eq!(static_symbol(epoch), "velt_process_str_epoch");
        for (i, h) in HOOKS.iter().enumerate() {
            let named = of_static_symbol(&static_symbol(h));
            match h.sig {
                Sig::ProcessStatic => {
                    assert_eq!(named, Some(i), "{}", h.name);
                    assert!(process_static(&h.qualified()).is_some_and(|p| p.name == h.name));
                }
                _ => assert_eq!(named, None, "{}", h.name),
            }
        }
        assert_eq!(of_static_symbol("velt_static_atomic_7"), None);
    }
}
