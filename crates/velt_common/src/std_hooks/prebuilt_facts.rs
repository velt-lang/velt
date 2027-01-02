//! What the prebuilt objects take of the facts of a program (`stdUsed`).

use super::{EXECUTOR, REGEX};

/// Per object: the facts of a program its code reads (`stdUsed(name)`, which lowering answers
/// from the `noteStdUse(name)` the program reaches) that code outside its modules notes. The
/// object is compiled once for every program, so its world notes them all: a guard turned on
/// takes the general path, right for any program (the executor's Node timer order, empty in a
/// program without Node timers). A fact its modules note needs no entry: the object reaches them.
const FACTS_ON: &[(&str, &[&str])] = &[
    // std/prelude/timers.velt and std/task/signal_timeout.velt note the first, std/task/catch_sched.velt
    // the second.
    (EXECUTOR, &["nodeTimers", "catchesPanics"]),
    (REGEX, &["regexTables"]), // By the check: velt_sema `regex_tables.rs`.
];

/// The facts object `object` is compiled with on ([`FACTS_ON`]): none for most.
pub fn facts_on(object: &str) -> &'static [&'static str] {
    (FACTS_ON.iter())
        .find(|(m, _)| *m == object)
        .map_or(&[], |(_, list)| list)
}

/// The fact of a library (`velt build --emit lib`), which doesn't link the executor's object.
pub const LIBRARY: &str = "library";

/// The facts only std's own tests note (waits at chosen points), off in the executor's object: such a test links none.
pub const TESTS_ONLY: &[&str] = &[
    "orderDeliverPause",
    "orderFlightPause",
    "orderGrantPause",
    "orderTakePause",
];
