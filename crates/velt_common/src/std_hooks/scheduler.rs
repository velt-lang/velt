//! Which executor lowering calls (#2649): the executor in Velt (std/lang/hooks/sched.velt) on every
//! native target since the switch; a wasm target keeps `velt_rt_wasm`'s (lowering's `std_sched`).

/// The environment variable that selected the executor in Velt at compile time before the
/// switch (`VELT_SCHEDULER=std`, #2649 step 3.1). The compiler no longer reads it: it is accepted
/// and ignored, and the runtime doesn't read it either.
pub const SCHEDULER_ENV: &str = "VELT_SCHEDULER";

/// Is the executor in Velt the program's (on a native target)? Always, since the switch (#2649):
/// sema checks std/lang/hooks/sched for live code that runs on it and lowering calls its hooks
/// (`sched_block_on`, `sched_spawn`, `sched_yield`, `sched_finish`) in place of the runtime's
/// executor. Kept for its callers until #2649 D3 removes it.
pub fn std_scheduler() -> bool {
    true
}

/// The externs std declares whose jobs the executor in Velt does (lowering calls its hooks in
/// their place, velt_vir `lower/sched.rs`): the prelude's microtasks (std/prelude/promise.velt),
/// `new Promise`'s latch and task ids (std/lang/promise/settle.velt), the prelude's timers
/// (std/prelude/timers.velt) and the process lifetime. Live code that calls one runs on the
/// executor, as code that is async does (velt_sema `lazy_std`, #2649 P3(a)).
pub const SCHED_EXTERNS: &[&str] = &[
    "velt_sched_microtask",
    "velt_sched_latch_new",
    "velt_sched_latch_free",
    "velt_sched_latch_open",
    "velt_sched_latch_wait",
    "velt_sched_keep_alive_acquire",
    "velt_sched_keep_alive_release",
    SCHED_UNREF_DUE,
    "velt_sched_timer_new",
    "velt_sched_timer_turn",
    "velt_sched_timer_again",
    "velt_sched_timer_clear",
    "velt_sched_timer_free",
    "velt_sched_uncaught_now",
    "velt_sched_task_id",
];

/// The prelude's question of a due `unref()`'d timer (std/prelude/timers.velt, an async extern).
/// The executor itself asks the runtime the same through a `declare c` of that symbol, which
/// stays the runtime's.
pub const SCHED_UNREF_DUE: &str = "velt_sched_timer_unref_due";
