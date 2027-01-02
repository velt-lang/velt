//! Work nobody waits for, beside a program somebody uses (`velt dev` renews what it keeps of a version that
//! runs): on one core, and at the lowest priority there is. Each of its threads says so for itself ([`starts`]),
//! as not every system has a thread take after the one that started it.

use std::cell::Cell;

thread_local! {
    /// What lowers a thread's priority, on a thread of such work.
    static ON: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// Is this thread one of such work? For a thread it starts ([`starts`]).
pub fn now() -> Option<fn()> {
    ON.get()
}

/// This thread, just begun, belongs to the work of the thread that had `of` ([`now`]), to its end.
pub fn starts(of: Option<fn()>) {
    if let Some(lower) = of {
        ON.set(of);
        lower();
    }
}
