//! Which goldens the browser glue runs (`goldens_in_the_browser_glue` in wasm_goldens.rs) besides
//! the M1, M2 and M3 ones, and which it leaves out.

/// The `lang` goldens that also run in the browser glue (`goldens_in_the_browser_glue`, with the
/// M1, M2 and M3 ones): the executor's order, which a JS host runs on the executor in Velt as
/// natively and on WASI (#3905), where the runtime's executor it ran on before differed from
/// Node (https://veltlang.com/docs/reference/async/), std's table of views, and numbers.
pub const BROWSER_LANG: &[&str] = &[
    // The powers a double's digits need are made there, not read from a table.
    "number_every_power",
    // Before: the runtime's race orders its losers' steps differently from Node (#3077).
    "promise_race_array_mixed",
    "promise_race_running_call",
    "promise_race_inline_children_order",
    // Before: a shared promise settling resumed its waiters at the executor's next step instead of
    // queueing them as microtasks, and a converted promise's rejection is reported as its own (no
    // views, #1682).
    "await_order_resolve",
    "promise_shared_inflight",
    "promise_shared_orphan",
    "promise_shared_orphan_task",
    "promise_shared_sync_main",
    "promise_shared_sync_main_module",
    "promise_identity_bounded",
    "promise_identity_converted_rejects",
    "promise_identity_defer",
    "promise_identity_defer_rejects",
    "promise_identity_defer_twice",
    "promise_identity_rejection",
    "promise_widen_compare",
    // The combinators of the executor in Velt settle in the microtask Node runs for their
    // deciding input, and a promise `resolve` settled resumes its one waiter in the microtask
    // `resolve` queued; the runtime's keep the steps they had.
    "promise_all_settled_resolver_ticks",
    "promise_combinator_ticks_pending",
    "promise_combinator_ticks_settled",
    "promise_combinator_ticks_stored",
    "promise_shared_resolve_ticks",
    // The executor in Velt gives up a promise nobody can settle and nobody holds; the runtime's
    // keeps it parked (#3247), and a spawned task parked on one (#3126).
    "promise_abandoned_freed",
    "task_parked_freed",
    // Before: the runtime's `yieldNow()` wakes at once instead of taking its turn after the microtasks
    // queued before it, as the executor in Velt does (#3307).
    "yield_now_order",
    "yield_now_immediates",
    "yield_now_due_sleep",
    "yield_now_turn_passed",
    // Promise.race of an async call and a timer (#3919).
    "promise_race_async_call_timer",
    // Weak collections: their core's memory on a JS host is the runtime's, which has no C library
    // (`#weak-os`, weak_os_js.velt, #4478).
    "any_view_weak",
    "weak_capture_trace",
    "weak_local_generator",
    "weak_global_tasks",
    // Programs with views: the lock of std's table of views calls no C function in the browser
    // glue (#4027).
    "views_table",
    "views_table_async",
];
/// Goldens that need a file system (not available to browser modules).
pub const NEEDS_FS: &[&str] = &["fs"];
