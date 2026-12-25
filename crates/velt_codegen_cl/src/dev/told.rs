//! Telling the running program that functions were swapped.

use std::sync::atomic::Ordering;

use super::DevSession;

impl DevSession {
    /// A swap that compiled `functions` is in place, the last thing to do of it: the word that
    /// loops compare before they await a function of their own version (velt_vir
    /// `tls::SWAPS_WORD`), where the program has it.
    pub(super) fn tell(&self, functions: usize) {
        let word = |name| self.static_atomics.get(&velt_vir::tls::stable_id(name));
        if let (Some(swaps), true) = (word(velt_vir::tls::SWAPS_WORD), functions > 0) {
            swaps.store(u64::from(self.swaps), Ordering::Release);
        }
    }
}
