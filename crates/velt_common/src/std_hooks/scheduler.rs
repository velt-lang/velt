//! The externs whose jobs the executor in Velt (std/lang/hooks/sched.velt, #2649) does: it runs
//! every program's tasks, natively and on WebAssembly (#3905).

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
