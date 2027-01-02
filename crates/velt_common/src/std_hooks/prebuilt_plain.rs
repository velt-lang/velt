//! WebAssembly's executor comes as two objects in one file (veltc `std_cache/prebuilt_pair.rs`): the
//! full one for any program, and a plain one for a program that hands no promise to another task, awaits
//! none from two places, sets no Node timer and yields nowhere.

use crate::std_hooks::Hook;

/// The facts the executor's plain object is without (WebAssembly's, [`in_plain`]): what they
/// switch on is a third of its code, which most programs that await never run.
pub const PLAIN_WITHOUT: &[&str] = &[
    "handedRejections",
    "inputInPoll",
    "nodeTimers",
    "shares",
    "yields",
];

/// The executor's hooks only its full object has: those that note a fact of [`PLAIN_WITHOUT`], and
/// those a program calls only where other code notes one with them (std/prelude/timers.velt). (A
/// promise shared may be handed over with the call that shares it, sched_share_hand.velt.) So a
/// program that calls none of them has none of the facts, and its object is the plain one; which
/// one it is follows from the program alone.
const FULL_ONLY: &[&str] = &[
    "sched_all_hand",
    "sched_module_promises",
    "sched_share",
    "sched_timer_again",
    "sched_timer_clear",
    "sched_timer_free",
    "sched_timer_new",
    "sched_timer_turn",
    "sched_transfer",
    "sched_yield",
    "sched_yield_drop",
    "sched_yield_fut",
    "sched_yield_ready",
];

/// Has the executor's plain object hook `h`, one of the executor's ([`FULL_ONLY`])?
pub fn in_plain(h: &Hook) -> bool {
    FULL_ONLY.binary_search(&h.name).is_err()
}
