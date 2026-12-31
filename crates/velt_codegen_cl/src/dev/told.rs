//! Telling the running program that functions were swapped: the loops that await a function of the
//! version they were compiled with, and `velt/dev`'s `swaps` and `onSwap` (std/dev/swaps.velt). Their
//! words are static atomics of the session.

use std::sync::atomic::Ordering;

use super::DevSession;

/// The qualified names of the words of std/dev/swaps.velt, with their types as `tls::stable_id`
/// takes them.
const SWAPS: &str = "std/dev/swaps::SWAPS:U64";
const ON_SWAP: &str = "std/dev/swaps::ON_SWAP:U64";

impl DevSession {
    /// Does the program ask to be told of swaps (`onSwap`), as one does that makes anew what they leave?
    pub fn takes_part(&self) -> bool {
        let word = self.static_atomics.get(&velt_vir::tls::stable_id(ON_SWAP));
        word.is_some_and(|w| w.load(Ordering::Acquire) != 0)
    }

    /// How many values live of the closure named `name` in the source, or
    /// [`velt_vir::tls::LIVING_UNCOUNTED`] and more where one was made that isn't counted.
    pub fn living(&self, name: &str) -> u64 {
        let word = self.static_atomics.get(&velt_vir::tls::living_word(name));
        // (Without a word no version had code that makes one.)
        word.map_or(0, |w| w.load(Ordering::Acquire))
    }

    /// A swap that compiled `functions` is in place, the last thing to do of it: the word that
    /// loops compare before they await a function (velt_vir `tls::SWAPS_WORD`), the program's
    /// count, then the function that calls those it asked for. Nothing where it uses none of them.
    pub(super) fn tell(&mut self, functions: usize) {
        if functions == 0 {
            return;
        }
        self.tell_outdated(self.old_code.swaps());
        let word = |name| self.static_atomics.get(&velt_vir::tls::stable_id(name));
        for swaps in [velt_vir::tls::SWAPS_WORD, SWAPS]
            .into_iter()
            .filter_map(word)
        {
            swaps.store(u64::from(self.old_code.swaps()), Ordering::Release);
        }
        let wake = word(ON_SWAP).map_or(0, |w| w.load(Ordering::Acquire));
        if wake != 0 {
            // SAFETY: `onSwap` stores std's own `CFunction<() => void>`: a C function without
            // parameters or result that may be called on any thread. Its address is its
            // trampoline's, which stays for the session and leads to its newest code, and a version
            // without it restarts the program (`classify::removed_entry_point`).
            let wake = unsafe { std::mem::transmute::<usize, extern "C" fn()>(wake as usize) };
            wake();
        }
    }
}
