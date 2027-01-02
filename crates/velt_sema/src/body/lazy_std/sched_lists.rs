//! The executor's hook lists that sema checks when live code runs on the executor
//! ([`super::sched_hooks`]).

use super::demanded;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// The executor in Velt's hooks (velt_common `std_hooks.rs`, `sched_*`), which lowering calls on a
/// native target ([`super::sched_hooks`]).
pub(crate) const SCHED_HOOKS: &[&str] = &[
    velt_common::std_hook!(program_thread),
    velt_common::std_hook!(sched_export_enter),
    velt_common::std_hook!(sched_export_exit),
    velt_common::std_hook!(sched_block_on),
    velt_common::std_hook!(sched_yield),
    velt_common::std_hook!(sched_yield_fut),
    velt_common::std_hook!(sched_yield_ready),
    velt_common::std_hook!(sched_yield_drop),
    velt_common::std_hook!(sched_finish),
    velt_common::std_hook!(sched_box),
    velt_common::std_hook!(sched_stays),
    velt_common::std_hook!(sched_call_free),
    velt_common::std_hook!(sched_free),
    velt_common::std_hook!(sched_start),
    velt_common::std_hook!(sched_detach),
    velt_common::std_hook!(sched_transfer),
    velt_common::std_hook!(sched_share),
    velt_common::std_hook!(sched_fut_id),
    velt_common::std_hook!(sched_fut_alias),
    velt_common::std_hook!(sched_fut_views),
    velt_common::std_hook!(sched_handled),
    velt_common::std_hook!(sched_peek),
    velt_common::std_hook!(sched_await_tick),
    velt_common::std_hook!(sched_all_tick),
    velt_common::std_hook!(sched_all_behind),
    velt_common::std_hook!(sched_all_hand),
    velt_common::std_hook!(sched_await_ready),
    velt_common::std_hook!(sched_tla_at),
    velt_common::std_hook!(sched_all),
    velt_common::std_hook!(sched_race),
    velt_common::std_hook!(sched_exit),
    velt_common::std_hook!(sched_uncaught_first),
    velt_common::std_hook!(sched_quiet),
    velt_common::std_hook!(sched_module_state),
    velt_common::std_hook!(sched_module_block),
    velt_common::std_hook!(sched_module_ready),
    velt_common::std_hook!(sched_module_promises),
    velt_common::std_hook!(sched_module_fixed),
    velt_common::std_hook!(sched_module_lasting),
    velt_common::std_hook!(sched_module_touch),
    velt_common::std_hook!(sched_module_with),
    velt_common::std_hook!(sched_module_with_end),
];

/// Is `hook` one of the executor's, which are checked only where live code runs on it?
pub(super) fn has(hook: &str) -> bool {
    SCHED_HOOKS.contains(&hook)
        || SCHED_JOBS.iter().any(|j| j.1 == hook)
        || HOST_HOOKS.contains(&hook)
        || super::MODULE_HOOKS.contains(&hook)
}

/// What std's code asks the executor for by name, with the hook lowering calls for it (velt_vir
/// `lower/sched.rs`): the externs it serves (velt_common `SCHED_EXTERNS`), `sleep` and `spawn`. Each hook is
/// checked once live code asks for its job ([`sched_job_hooks`]), so a program that only
/// awaits has no timer's code checked.
pub(super) const SCHED_JOBS: &[(&str, &str)] = &[
    (
        "velt_sched_microtask",
        velt_common::std_hook!(sched_microtask),
    ),
    (
        "velt_sched_latch_new",
        velt_common::std_hook!(sched_latch_new),
    ),
    (
        "velt_sched_latch_free",
        velt_common::std_hook!(sched_latch_free),
    ),
    (
        "velt_sched_latch_open",
        velt_common::std_hook!(sched_latch_open),
    ),
    (
        "velt_sched_latch_wait",
        velt_common::std_hook!(sched_latch_wait),
    ),
    (
        "velt_sched_keep_alive_acquire",
        velt_common::std_hook!(sched_keep_alive_acquire),
    ),
    (
        "velt_sched_keep_alive_release",
        velt_common::std_hook!(sched_keep_alive_release),
    ),
    (
        "velt_sched_timer_unref_due",
        velt_common::std_hook!(sched_unref_due),
    ),
    (
        "velt_sched_timer_new",
        velt_common::std_hook!(sched_timer_new),
    ),
    (
        "velt_sched_timer_turn",
        velt_common::std_hook!(sched_timer_turn),
    ),
    (
        "velt_sched_timer_again",
        velt_common::std_hook!(sched_timer_again),
    ),
    (
        "velt_sched_timer_clear",
        velt_common::std_hook!(sched_timer_clear),
    ),
    (
        "velt_sched_timer_free",
        velt_common::std_hook!(sched_timer_free),
    ),
    (
        "velt_sched_uncaught_now",
        velt_common::std_hook!(sched_uncaught_now),
    ),
    ("velt_sched_task_id", velt_common::std_hook!(sched_task_id)),
    (SLEEP, velt_common::std_hook!(sched_sleep)),
    (SPAWN, velt_common::std_hook!(sched_spawn)),
    (SPAWN, velt_common::std_hook!(sched_spawn_fut)),
    (SPAWN, velt_common::std_hook!(sched_pinned)),
];

/// `sleep` in [`SCHED_JOBS`], an intrinsic and no extern.
pub(super) const SLEEP: &str = "sleep";

/// `spawn` in [`SCHED_JOBS`], an intrinsic: three hooks. The first two note the use "spawns", without
/// which the executor is its one thread (std/lang/hooks/sched_workers.velt `startAlone`).
pub(super) const SPAWN: &str = "spawn";

/// The bits of job `name` in a set of [`SCHED_JOBS`], one for each hook; 0 for what is none.
pub(super) fn job_bit(name: &str) -> u32 {
    (SCHED_JOBS.iter().enumerate())
        .filter(|(_, j)| j.0 == name)
        .fold(0, |bits, (i, _)| bits | 1 << i)
}

/// Adds the hooks of the jobs live code asks the executor for ([`SCHED_JOBS`]) to `found`, each the
/// first time.
pub(super) fn sched_job_hooks(cx: &mut Ctx, found: &mut Vec<DefId>) {
    let new = cx.lazy.live.jobs & !cx.lazy.sched_jobs;
    if new == 0 {
        return;
    }
    if cx.lazy.live.finishing {
        // As the executor itself ([`super::sched_hooks`]): the next round has them.
        cx.lazy.live.late.jobs |= new;
        return;
    }
    cx.lazy.sched_jobs |= new;
    if super::hook_stubs::executor_declared(cx) {
        return;
    }
    let asked = |i: &usize| new & (1 << i) != 0;
    let names: Vec<&str> = ((0..SCHED_JOBS.len()).filter(asked))
        .map(|i| SCHED_JOBS[i].1)
        .collect();
    demanded::hooks(cx, &names, found);
}

/// The debug cell check's hooks under the executor in Velt (sched_cells.velt): only a debug
/// compiler emits the checks (velt_vir `LowerOptions::cell_checks`), so only it loads them.
pub(super) const SCHED_CELL_HOOKS: &[&str] = &[
    velt_common::std_hook!(sched_cell_new),
    velt_common::std_hook!(sched_cell_use),
    velt_common::std_hook!(sched_cell_give),
    velt_common::std_hook!(sched_cell_copy),
    velt_common::std_hook!(sched_cell_free),
    velt_common::std_hook!(sched_cell_handing),
];

/// A JS host's turns on the executor in Velt (sched_host.velt), checked with [`SCHED_HOOKS`] on
/// wasm32 only: lowering calls them only for a JS host.
pub(crate) const HOST_HOOKS: &[&str] = &[
    velt_common::std_hook!(sched_host_main),
    velt_common::std_hook!(sched_host_promise),
];

/// A library's start on the executor in Velt (sched_library.velt), checked with [`SCHED_HOOKS`]
/// when the program is built as one.
pub(super) const LIBRARY_HOOKS: &[&str] = &[
    velt_common::std_hook!(sched_library_main),
    velt_common::std_hook!(library_runs),
];

/// What a C function that runs on the program's first thread alone asks first (velt_vir
/// `c_export.rs`), in a program with one.
pub(super) fn first_thread_hook(cx: &mut Ctx, found: &mut Vec<DefId>) {
    if cx.c_exports.iter().any(|e| e.first) {
        cx.demand_std(velt_common::std_module!(lang_hooks_program_thread));
        let hooks = [
            velt_common::std_hook!(program_thread),
            velt_common::std_hook!(on_program_thread),
        ];
        demanded::hooks(cx, &hooks, found);
    }
}
