//! Ending a build that nobody waits for any more: `velt dev` checks a version behind the running program
//! (veltc `dev/swap/behind.rs`), and a save that has to be built itself needs the compiler at once.
//!
//! The build unwinds ([`Stopped`]), at places where it is between two functions, to who started it, who
//! drops everything it made. A process has one such build at a time, so asking is a word of the process.

use std::sync::atomic::{AtomicBool, Ordering};

static ASKED: AtomicBool = AtomicBool::new(false);

/// Has the build under way read its sources?
static READ: AtomicBool = AtomicBool::new(false);

/// What a build that was stopped unwinds with.
pub struct Stopped;

/// The build under way is to stop (`true`), or the next one is not (`false`).
pub fn ask(stop: bool) {
    ASKED.store(stop, Ordering::Relaxed);
}

/// The build under way has read every source, and what is saved from now on is not in it (`true`), or
/// one begins.
pub fn has_read(read: bool) {
    READ.store(read, Ordering::Release);
}

/// Is what is saved now not in the build under way?
pub fn is_past_reading() -> bool {
    READ.load(Ordering::Acquire)
}

/// Was the build under way asked to stop?
pub fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

/// Ends the build here if it was asked to.
#[inline]
pub fn here() {
    if asked() {
        // (No message: it is no error.)
        std::panic::resume_unwind(Box::new(Stopped));
    }
}
