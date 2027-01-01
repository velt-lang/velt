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
    velt_common::std_hook!(sched_spawn),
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
    velt_common::std_hook!(sched_microtask),
    velt_common::std_hook!(sched_latch_new),
    velt_common::std_hook!(sched_latch_free),
    velt_common::std_hook!(sched_latch_open),
    velt_common::std_hook!(sched_latch_wait),
    velt_common::std_hook!(sched_keep_alive_acquire),
    velt_common::std_hook!(sched_keep_alive_release),
    velt_common::std_hook!(sched_unref_due),
    velt_common::std_hook!(sched_tla_at),
    velt_common::std_hook!(sched_spawn_fut),
    velt_common::std_hook!(sched_pinned),
    velt_common::std_hook!(sched_sleep),
    velt_common::std_hook!(sched_all),
    velt_common::std_hook!(sched_race),
    velt_common::std_hook!(sched_timer_new),
    velt_common::std_hook!(sched_timer_turn),
    velt_common::std_hook!(sched_timer_again),
    velt_common::std_hook!(sched_timer_clear),
    velt_common::std_hook!(sched_timer_free),
    velt_common::std_hook!(sched_uncaught_now),
    velt_common::std_hook!(sched_exit),
    velt_common::std_hook!(sched_uncaught_first),
    velt_common::std_hook!(sched_quiet),
    velt_common::std_hook!(sched_module_state),
    velt_common::std_hook!(sched_module_block),
    velt_common::std_hook!(sched_module_ready),
    velt_common::std_hook!(sched_module_fixed),
    velt_common::std_hook!(sched_module_touch),
    velt_common::std_hook!(sched_module_with),
    velt_common::std_hook!(sched_module_with_end),
    velt_common::std_hook!(sched_task_id),
];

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
