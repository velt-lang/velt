//! Telling the running program that functions were swapped: `velt/dev`'s `swaps` and `onSwap`
//! (std/dev/swaps.velt), whose words are static atomics of the session.

use std::sync::atomic::Ordering;

use super::DevSession;

/// The qualified names of the two words, with their types as `tls::stable_id` takes them.
const SWAPS: &str = "std/dev/swaps::SWAPS:U64";
const ON_SWAP: &str = "std/dev/swaps::ON_SWAP:U64";

impl DevSession {
    /// A swap that compiled `functions` is in place, the last thing to do of it: the program's
    /// count, then the function it asked to be called. Nothing where it uses neither.
    pub(super) fn tell(&self, functions: usize) {
        if functions == 0 {
            return;
        }
        let word = |name| self.static_atomics.get(&velt_vir::tls::stable_id(name));
        if let Some(swaps) = word(SWAPS) {
            swaps.store(u64::from(self.swaps), Ordering::Release);
        }
        let wake = word(ON_SWAP).map_or(0, |w| w.load(Ordering::Acquire));
        if wake != 0 {
            // SAFETY: `onSwap` stores a `CFunction<() => void>` or 0: a C function without
            // parameters or result that may be called on any thread. Its address is its
            // trampoline's, which stays for the session and leads to its newest code, and a version
            // without it restarts the program (`classify::removed_entry_point`).
            let wake = unsafe { std::mem::transmute::<usize, extern "C" fn()>(wake as usize) };
            wake();
        }
    }
}
