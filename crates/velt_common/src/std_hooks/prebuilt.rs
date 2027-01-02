//! Prebuilt hook modules (#1728, #2196): an on-demand hook module whose `prebuilt` entries take
//! and return only numbers, `bool`s and strings is compiled once, with everything it reaches,
//! into one object of the build cache (`veltc` `driver/prebuilt`). Where a build finds that
//! object, sema checks a `hookCall` of such an entry as a call of the declared function
//! [`symbol`] (`velt_sema` `lazy_std/hook_stubs.rs`), as it checks any extern, and a `lowered` entry its constructs demand is declared the same way, which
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
//! - a `&mut string` parameter: the address of the caller's string value, which the callee may
//!   rewrite in place, giving up the reference it held (`strAppend`, `s += t` in place);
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
//! named by its first module ([`object_of`]): the executor in Velt's modules ([`EXECUTOR`]). On
//! WebAssembly it serves module_blocks.velt too, whose own object no build links there
//! ([`for_target`]). Natively programs without the executor reach that module and the stdout
//! writer, so each keeps an object of its own, whose entry points the executor's calls: a program
//! that links the executor's links them with it ([`calls_objects`]). Only native debug builds link
//! the executor's: a release build compiles the executor in ([`executor_object`]).
//! Its private modules are imported by std modules outside them too (`AbortSignal`'s, the
//! sockets', child processes'): on WebAssembly a program that loads one loads the executor with
//! it, and calls none of the object (`velt_sema` `lazy_std/hook_stubs.rs`: such a module loads
//! before any hook is declared). Natively its entries serve such a program.
//!
//! **Entries.** The executor's native object also defines std's plain functions (#5249): of the
//! modules [`entry_module`] names, every free function that crosses as a hook does (and takes or
//! returns C addresses), throws nothing and is neither generic nor `async`, under
//! `velt_obj_<its symbol>`; one that reports its caller's site when it stops takes that site as its
//! last parameter, as in a program. A program loads those modules for their signatures: the body
//! of an entry it reaches is neither checked, lowered nor compiled (`velt_sema` `entries.rs`,
//! `velt_vir` `lower/entries.rs`), and the other functions of the module, generic or `async`, are
//! the program's own. So both work on the module's state, which is the program's: each static
//! atomic of a number or `bool` the object uses goes by a symbol made of its id (`velt_word_<id>`),
//! which the program defines, and a thread-local value by its id's as always. What a program can
//! have in one copy only is never in an entry, which the object's build enforces (veltc
//! `std_cache/prebuilt_entries.rs`): a word that holds a reference, a function told by its address
//! (`fnAddress`) that is no entry itself, a module constant's symbol, `async` code, and the catch of
//! a panic, by which lowering knows that the program's frames unwind. The object is compiled for
//! the general program: with every fact its code reads on, and in two versions, one for a program
//! that catches panics and one without cleanup pads (veltc `std_cache/prebuilt_pair.rs`). The facts
//! its code notes hold for the program.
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

#[path = "entry_modules.rs"]
mod entry_modules;
pub use entry_modules::{entry_module, ENTRY_MODULES};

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

/// The process statics only the executor's object shares with the program ([`EXECUTOR`]): `performance.now()`'s origin, which its timers count from, the environment's
/// lock and own-variable bits, which its debug switches read with, and the off-task hub's link.
/// In a build that never links it ([`executor_object`]) each is an ordinary static atomic of the
/// program's, under no symbol.
const EXECUTOR_STATICS: &[&str] = &["clock_origin", "env_lock", "env_own", "share_off_link"];

/// Is process static `h` the program's word under its symbol ([`static_symbol`]) in a build that
/// may link the executor's object (`executor`, [`executor_object`]) or not: every one in the
/// first, else those the runtime or another object reads ([`EXECUTOR_STATICS`] aren't).
pub fn shares_static(h: &Hook, executor: bool) -> bool {
    executor || !EXECUTOR_STATICS.contains(&h.name)
}

/// The index in [`HOOKS`] of the prebuilt hook whose entry point is `symbol`.
pub fn of_symbol(symbol: &str) -> Option<usize> {
    let name = symbol.strip_prefix(PREFIX)?;
    HOOKS.iter().position(|h| h.prebuilt && h.name == name)
}

/// The prebuilt hooks a module constant's initializer may call as pure functions: each computes
/// its result from its arguments alone (no effects, no state, the same result for the same
/// arguments) and throws nothing (the prelude's method checks the arguments first). velt_sema
/// (`body/pure_hooks.rs`) takes a call of one as pure whether it reaches the entry, the stub or
/// the definition, so a constant it initializes is a value in every build; a call of any other
/// prebuilt hook is not pure. Each is a hook std calls by role, its object keeping no state of its
/// own ([`private`]), and throws nothing by the table (checked by `prebuilt_tests.rs`).
const PURE: &[&str] = &[
    "number_to_exponential",
    "number_to_precision",
    "number_to_fixed",
    "number_parse_long",
    "number_shortest",
    "string_trim",
    "string_trim_start",
    "string_trim_end",
    "string_join",
    "string_replace",
    "string_replace_all",
    "string_to_upper",
    "string_to_lower",
    "string_slice",
    "string_repeat",
    "string_pad_start",
    "string_pad_end",
];

/// Is prebuilt hook `h` pure ([`PURE`])?
pub fn pure(h: &Hook) -> bool {
    h.prebuilt && PURE.contains(&h.name)
}

/// Per prebuilt module (its table entry): the std modules whose state its object keeps as its own
/// (module docs, "State"), the module itself among them; the executor's native object shares its
/// state with the program instead ("Entries"). Each is imported only by the others of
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
    // The cycle collector (#3119): its counters, its table of descriptors, each thread's set
    // outside every task and its spare chunks. Not cycles_due.velt, whose word it shares with the
    // program ([`THREAD_SHARED`]).
    (
        "lang_hooks_cycles",
        &[
            "std/lang/hooks/cycles",
            "std/lang/hooks/cycles_blocks",
            "std/lang/hooks/cycles_callback",
            "std/lang/hooks/cycles_collect",
            "std/lang/hooks/cycles_garbage",
            "std/lang/hooks/cycles_group",
            "std/lang/hooks/cycles_holds",
            "std/lang/hooks/cycles_notes",
            "std/lang/hooks/cycles_owner_sched",
            "std/lang/hooks/cycles_roots",
            "std/lang/hooks/cycles_slots",
            "std/lang/hooks/cycles_stats",
            "std/lang/hooks/cycles_steps",
            "std/lang/hooks/cycles_table",
            "std/lang/hooks/cycles_walks",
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
    // The executor in Velt (#3905, #5249, [`EXECUTOR`]): its tasks, timers, wakers and lock, which
    // programs reach through its hooks alone. One outside the list that imports one (abort signals,
    // the sockets, child processes) is loaded only with the executor itself: a program that loads
    // one calls no entry point of the object (`velt_sema` `lazy_std/hook_stubs.rs`).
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
            "std/lang/hooks/sched_cells_names",
            "std/lang/hooks/sched_cells_report",
            "std/lang/hooks/sched_debug",
            "std/lang/hooks/sched_end",
            "std/lang/hooks/sched_exit",
            "std/lang/hooks/sched_fire",
            "std/lang/hooks/sched_foreign",
            "std/lang/hooks/sched_foreign_timer",
            "std/lang/hooks/sched_fut_root",
            "std/lang/hooks/sched_gather",
            "std/lang/hooks/sched_handed_later",
            "std/lang/hooks/sched_host",
            "std/lang/hooks/sched_id",
            "std/lang/hooks/sched_io",
            "std/lang/hooks/sched_io_table",
            "std/lang/hooks/sched_io_wait",
            "std/lang/hooks/sched_io_write",
            // The workers' isolates (#5224): a program that installs a value on the
            // workers loads them (velt/task's install.velt imports sched_isolate_pin.velt), so it
            // compiles the executor with them; in the object their hooks take the path of a
            // program without isolates (`stdUsed("isolates")`).
            "std/lang/hooks/sched_isolate",
            "std/lang/hooks/sched_isolate_blocks",
            "std/lang/hooks/sched_isolate_fields",
            "std/lang/hooks/sched_isolate_pin",
            "std/lang/hooks/sched_join",
            "std/lang/hooks/sched_join_dead",
            "std/lang/hooks/sched_latch",
            "std/lang/hooks/sched_lead",
            "std/lang/hooks/sched_lock",
            "std/lang/hooks/sched_loop",
            "std/lang/hooks/sched_main_end",
            "std/lang/hooks/sched_make",
            "std/lang/hooks/sched_mem",
            "std/lang/hooks/sched_micro",
            "std/lang/hooks/sched_mode",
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
            "std/lang/hooks/sched_output",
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
            "std/lang/hooks/sched_trim",
            "std/lang/hooks/sched_turn_ack",
            "std/lang/hooks/sched_turn_fresh",
            "std/lang/hooks/sched_turn_hold",
            "std/lang/hooks/sched_turn_order",
            "std/lang/hooks/sched_turn_transit",
            "std/lang/hooks/sched_turn_work",
            "std/lang/hooks/sched_wake",
            "std/lang/hooks/sched_wake_away",
            "std/lang/hooks/sched_wake_pause",
            "std/lang/hooks/sched_worker_count",
            "std/lang/hooks/sched_workers",
            "std/lang/hooks/sched_yield",
            "std/lang/hooks/sched_yield_list",
            "std/lang/hooks/sched_yield_turn",
            // The reactor's wait on Windows: whether the timer resolution is raised.
            "std/lang/hooks/wait_win32",
        ],
    ),
    // The command-line arguments, read once and kept (#2196): `argList` reaches them by role.
    ("lang_hooks_process_argv", &["std/lang/hooks/process_argv"]),
    // A string's copy and drop (#2196 S4): every program's lowering reaches them by the hooks.
    ("lang_hooks_str_core", &["std/lang/hooks/str_core"]),
    // std's writer of stdout and stderr (#2196): its buffers, its lock and its counts, which the
    // program reaches through its entries alone (std/lang/hooks/out_hooked.velt).
    (
        "lang_hooks_out_native",
        &[
            "std/lang/hooks/out_native",
            "std/lang/hooks/stdout_buffer",
            "std/lang/hooks/stdout_shared",
            "std/lang/hooks/stdout_threads",
            "std/lang/hooks/stdout_block",
            "std/lang/hooks/stdout_lock",
            "std/lang/hooks/out_await",
            "std/lang/hooks/out_await_none",
            "std/lang/hooks/out_atexit",
            "std/lang/hooks/out_posix",
            "std/lang/hooks/out_darwin",
            "std/lang/hooks/out_linux",
            "std/lang/hooks/out_win32",
            "std/lang/hooks/out_exit_win32",
            "std/lang/hooks/out_wasi",
            "std/lang/hooks/out_write_all",
            "std/lang/hooks/stdout_buffer_one",
            "std/lang/hooks/stdout_stats",
            "std/lang/hooks/stdout_stats_none",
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
    // The engine of regular expressions reads the positions of a string that isn't ASCII; the marks
    // of a transfer and of a queue of drops, and where an error was thrown, are the thread's, as the
    // TLS engine has them below.
    (
        REGEX,
        &[
            "std/lang/hooks/drop_queue",
            "std/lang/hooks/thrown_at",
            "std/lang/hooks/transfer",
            "std/lang/string/positions",
        ],
    ),
    // The test of prebuilt hook modules: a value a program sets and the object reads.
    (
        "lang_hooks_prebuilt_probe",
        &["std/lang/hooks/prebuilt_probe_mark"],
    ),
    // The executor prints, translates string positions and reads the clock as the program does:
    // the console's per-thread marks, the translation cache, the clock's buffer and a thread's
    // scratch block for the C library's calls (mem_raw.velt);
    // the thread's record of `RwLock` readers, which the executor reads too (a pool thread
    // gives it back at its end, sched_blocking.velt); the end of a panic's mark of a thread
    // already ending the process (panic.velt `EXITING`), as the program's own panics read it; and
    // where the thread's last error was thrown (thrown_at.velt), which an uncaught error's report
    // reads, as the program's own throws write it; and which worker the thread is
    // (worker_here.velt), which the cycle collector asks on a native target; the mark of a call for
    // another task (cell_handing.velt), which the end of a caught panic's transfers clears.
    (
        EXECUTOR,
        &[
            "std/lang/hooks/cell_handing",
            "std/lang/hooks/clock_darwin",
            "std/lang/hooks/clock_linux",
            "std/lang/hooks/clock_wasi",
            "std/lang/hooks/clock_win32",
            "std/lang/hooks/mem_raw",
            "std/lang/hooks/panic",
            "std/lang/hooks/process",
            "std/lang/hooks/rw_self",
            "std/lang/hooks/thrown_at",
            "std/lang/hooks/worker_here",
            "std/lang/string/positions",
        ],
    ),
    // The cycle collector: the word that says a collection is due, which the program tests at each
    // `new` (cycles_due.velt); whether a transfer is under way; and which worker the thread is.
    (
        "lang_hooks_cycles",
        &[
            "std/lang/hooks/cycles_due",
            "std/lang/hooks/transfer",
            "std/lang/hooks/worker_here",
        ],
    ),
    // The TLS engine: the thread's marks of a transfer, of a queue of drops and of a walk through
    // function values, which its own code and the program's hand on to each other in one call of
    // it; where an error was thrown; and what an error's text is made with (the clock's buffer for
    // the time, the marks of the value being printed, the translation cache of string positions).
    (
        TLS,
        &[
            "std/lang/hooks/clock_darwin",
            "std/lang/hooks/clock_linux",
            "std/lang/hooks/clock_win32",
            "std/lang/hooks/drop_queue",
            "std/lang/hooks/inspect_cycles",
            "std/lang/hooks/inspect_layout_atoms",
            "std/lang/hooks/inspect_layout_cache",
            "std/lang/hooks/many_walk",
            "std/lang/hooks/thrown_at",
            "std/lang/hooks/transfer",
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

/// Per object: the std modules whose static atomics it may keep a copy of beside a program's own,
/// as each only remembers what any thread works out again to the same value.
const COPIED: &[(&str, &[&str])] = &[
    // The performance counter's frequency, fixed at boot (Windows' `#sched-os`; `RwLock` has it too).
    (EXECUTOR, &["std/lang/hooks/os_win32"]),
    (REGEX, &["std/text/regex/kept"]), // (Patterns compiled once; a block says itself that it stays.)
];

/// [`COPIED`] for every object: the powers WebAssembly works out instead of carrying them.
pub const COPIED_BY_ALL: &[&str] = &[POWERS, "std/lang/number/fives_small"];
const POWERS: &str = "std/lang/number/powers_small";
/// The modules whose static atomics object `object` may keep a copy of ([`COPIED`]).
pub fn copied(object: &str) -> &'static [&'static str] {
    let of = COPIED.iter().find(|(m, _)| *m == object);
    of.map_or(&[], |(_, list)| list)
}

/// Per object: the facts of a program its code reads (`stdUsed(name)`, which lowering answers
/// from the `noteStdUse(name)` the program reaches) that code outside its modules notes. The
/// object is compiled once for every program, so its world notes them all: a guard turned on
/// takes the general path, right for any program (the executor's Node timer order, empty in a
/// program without Node timers). A fact its modules note needs no entry: the object reaches them.
const FACTS_ON: &[(&str, &[&str])] = &[
    // std/prelude/timers.velt and std/task/signal_timeout.velt note the first, std/task/catch_sched.velt
    // the second.
    (EXECUTOR, &["nodeTimers", "catchesPanics"]),
];

/// The facts object `object` is compiled with on ([`FACTS_ON`]): none for most.
pub fn facts_on(object: &str) -> &'static [&'static str] {
    (FACTS_ON.iter())
        .find(|(m, _)| *m == object)
        .map_or(&[], |(_, list)| list)
}

/// The facts only std's own tests note, off in the executor's object: what they switch on makes a
/// program wait at chosen points. A program that notes one links no such object.
pub const TESTS_ONLY: &[&str] = &[
    "orderDeliverPause",
    "orderFlightPause",
    "orderGrantPause",
    "orderTakePause",
];

/// The modules whose thread-local values object `module_entry` uses as the program's ("State").
pub fn thread_shared(module_entry: &str) -> &'static [&'static str] {
    let of = THREAD_SHARED.iter().find(|(m, _)| *m == module_entry);
    of.map_or(&[], |(_, list)| list)
}

/// The hooks an object may call in the program that links it (module docs, "Calls out"): the
/// writer of stdout and stderr (#2196), whose buffers are the program's state, which the number
/// writers, the allocator's and the panics' reports reach, and whose start the executor's threads
/// run (`init_output`); and the end of a panic, whose mark of a thread that is already ending the
/// process is the program's. Each is a lowered hook no construct lists, of a module every program
/// loads, so every program defines it.
const CALLS_OUT: &[&str] = &[
    "write_str",
    "write_byte",
    "flush_for_exit",
    "init_output",
    "panic_exit",
];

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

/// The modules of the executor in Velt, whose hooks one object serves ([`EXECUTOR`]): they share
/// its state.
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

/// The object of the executor in Velt, named by its first module: it serves the hooks of
/// [`EXECUTOR_MODULES`]. On WebAssembly also those of module_blocks.velt
/// ([`BLOCKS_MODULE_ENTRY`]), whose blocks the executor reaches through its hooks and `velt_main`
/// drops at its end, so that a program has one copy of both; natively those are an object of
/// their own, which it calls ([`calls_objects`]).
pub const EXECUTOR: &str = "lang_hooks_sched";

/// The modules of the TLS engine behind a handle, whose hooks one object serves ([`TLS`]): they
/// share its code, all of the TLS engine and the crypto.
const TLS_MODULES: &[&str] = &[TLS, "net_tls_engine_client", "net_tls_engine_server"];

/// The object of the TLS engine, named by its first module: it serves the hooks of
/// [`TLS_MODULES`]. What crosses is a handle, numbers, strings and addresses, so the sockets, the
/// waits and the streams stay in the program (std/net/tls/fd_conn.velt).
pub const TLS: &str = "net_tls_engine_handle";

/// The object of the engine of regular expressions (std/text/regex/engine.velt): what crosses is the
/// address of a compiled pattern's block, numbers, strings and the addresses of lists.
pub const REGEX: &str = "text_regex_engine";

/// The modules of the executor on a JS host only (wasm32-unknown-unknown): the turns the host
/// drives (sched_host.velt). On a JS host the executor's object serves their hooks too, and keeps
/// their C functions the glue calls ([`kept_exports`]); on WASI, whose world can't compile them
/// (their host functions are the glue's), it serves none, and nothing calls them there.
pub const HOST_MODULES: &[&str] = &["lang_hooks_sched_host"];

/// Whether a build for WebAssembly (`wasm`) or not, `release` or debug, links the executor's
/// object ([`EXECUTOR`]) where it finds it: natively a debug build only, as a release build
/// compiles the executor into the program, whose code inlines it.
pub fn executor_object(wasm: bool, release: bool) -> bool {
    wasm || !release
}

/// Whether a `release` or debug build for WebAssembly (`wasm`) or not links object `object`: the
/// executor's as [`executor_object`] says, the TLS engine's ([`TLS`]) in debug builds only, as a
/// release build compiles it into the program, that of regular expressions ([`REGEX`]) in every
/// native build and in debug builds for WebAssembly, and every other.
pub fn linked_in(object: &str, wasm: bool, release: bool) -> bool {
    match object {
        EXECUTOR => executor_object(wasm, release),
        TLS => !release,
        REGEX => !(wasm && release),
        _ => true,
    }
}

/// The objects whose entry points object `object` calls natively, so that a program that links it
/// links them too: the executor's calls the blocks of module state and std's writer, which keep
/// state of their own that programs without the executor reach as well; the TLS engine's calls
/// the waiting of a `Mutex`, whose table of waiting threads a process has one of.
pub fn calls_objects(object: &str, wasm: bool) -> &'static [&'static str] {
    match object {
        EXECUTOR if !wasm => &[BLOCKS_MODULE_ENTRY, "lang_hooks_out_native"],
        TLS => &["lang_hooks_mutex_slow"],
        _ => &[],
    }
}

/// The object that serves the prebuilt hooks of module `module_entry` in a build for
/// WebAssembly (`wasm`) or not: the executor's for its modules ([`EXECUTOR`]), else the module's
/// own.
pub fn object_of(module_entry: &'static str, wasm: bool) -> &'static str {
    let executor = EXECUTOR_MODULES.contains(&module_entry);
    let wasm_only = HOST_MODULES.contains(&module_entry) || module_entry == BLOCKS_MODULE_ENTRY;
    match executor || wasm && wasm_only {
        true => EXECUTOR,
        false if TLS_MODULES.contains(&module_entry) => TLS,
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
/// or not, link object `object`: every object, with one for all the executor's modules
/// ([`EXECUTOR`]; natively in debug builds only, [`executor_object`]). On WebAssembly that one
/// serves module_blocks.velt and the JS host's modules too ([`object_of`]); builds there link
/// none of [`NATIVE_ONLY`]'s, and on a JS host none of [`C_CALLERS`]'.
pub fn for_target(object: &str, wasm: bool, host: bool) -> bool {
    // A module another's object serves has none of its own.
    if TLS_MODULES.contains(&object) && object != TLS {
        return false;
    }
    match wasm {
        true => {
            object == EXECUTOR
                || !EXECUTOR_MODULES.contains(&object)
                    && !HOST_MODULES.contains(&object)
                    && object != BLOCKS_MODULE_ENTRY
                    && !NATIVE_ONLY.contains(&object)
                    && !(host && C_CALLERS.contains(&object))
        }
        false => {
            object == EXECUTOR
                || !EXECUTOR_MODULES.contains(&object) && !HOST_MODULES.contains(&object)
        }
    }
}

/// The objects no WebAssembly build links, whose programs load the modules instead, as before: a
/// `Mutex`'s waiting, whose code reaches WASI's clock buffer, a thread-local value of a module the
/// program loads too (its copy would be state of its own); and the start-up check's work, which
/// WebAssembly's check, doing nothing, never calls; and the TLS engine, as there are no sockets.
const NATIVE_ONLY: &[&str] = &["lang_hooks_mutex_slow", "lang_hooks_cpu_found", TLS];

/// The objects that call C functions (weak references' and the cycle
/// collector's `calloc`, weak references' `sched_yield`): no JS host
/// build links them, as it has no C library; nothing there reaches their hooks. std's writer's
/// object is linked there: its writes are the glue's `write` (out_js.velt).
const C_CALLERS: &[&str] = &["lang_hooks_cycles", "lang_hooks_weak"];

/// Can a hook of signature `sig` be prebuilt: a function, neither generic, `async` nor
/// throwing, whose parameters are numbers and `bool`s (by value), `&string`s and `&mut string`s,
/// and whose result is a number, a `bool`, a `string`, `void` or `never` (module docs)?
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
            // A string the callee may rewrite in place (`strAppend`), by the caller's address.
            Mode::BorrowMut => matches!(p.ty, T::Str),
            Mode::Owned => false,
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
#[path = "prebuilt_tests.rs"]
mod tests;
