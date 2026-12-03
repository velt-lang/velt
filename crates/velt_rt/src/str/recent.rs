//! The heap epoch of the position cache (#377 phase 2b, docs/internals/design/strings.md
//! "Sequential indexing"). The cache is std's (std/lang/string/positions.velt, #2816): each
//! thread remembers its last translated positions, keyed by a string's address and `w1`, and an
//! entry of a heap string is valid while the epoch it was taken at is the current one. Freeing or
//! moving (growing) a buffer that may be remembered bumps the epoch first ([`buffer_gone`]), so a
//! new string that later gets the same address and `w1` is not mistaken for the old one. The
//! epoch is bumped before the memory is released, and a string reaches another thread only
//! through synchronization, so that thread sees the bump.
//!
//! The word is std's process static `STR_EPOCH` once the program hands it over ([`use_epoch`]).

use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

/// The heap epoch before the program hands over its own, and in what never does (the runtime's
/// tests, a host).
static FALLBACK_EPOCH: AtomicU64 = AtomicU64::new(0);

/// The heap epoch's word, bumped whenever a heap buffer that may be remembered is freed or moved:
/// std's process static `STR_EPOCH` once `velt_main` handed it over ([`use_epoch`], #2779), else
/// [`FALLBACK_EPOCH`].
static HEAP_EPOCH: AtomicPtr<AtomicU64> =
    AtomicPtr::new(&FALLBACK_EPOCH as *const AtomicU64 as *mut AtomicU64);

/// The heap epoch's word. A relaxed load: the handover happens before the program starts a
/// thread, and starting one synchronizes.
#[inline]
fn heap_epoch() -> &'static AtomicU64 {
    // SAFETY: the pointer is the fallback or the program's static (`use_epoch`), each of which
    // lives as long as the process.
    unsafe { &*HEAP_EPOCH.load(Ordering::Relaxed) }
}

/// From now on the heap epoch is the word at `word` (std's `STR_EPOCH`), raised first above every
/// epoch the fallback gave out, so no entry remembered before is valid after. `velt_main` calls it
/// (through `velt_rt_statics`) first thing, before the program starts a thread: no other thread
/// bumps the fallback meanwhile.
///
/// # Safety
/// `word` is the address of a word that lives as long as the process.
pub(crate) unsafe fn use_epoch(word: *const AtomicU64) {
    let w = &*word;
    w.fetch_max(FALLBACK_EPOCH.load(Ordering::Acquire) + 1, Ordering::AcqRel);
    HEAP_EPOCH.store(word as *mut AtomicU64, Ordering::Release);
}

/// A buffer with breadcrumbs is about to be freed or moved: forget every remembered position in
/// a heap string.
#[cold]
pub(super) fn buffer_gone() {
    heap_epoch().fetch_add(1, Ordering::Release);
}

/// The heap epoch (tests: freeing a remembered buffer bumps it).
#[cfg(test)]
pub(super) fn epoch() -> u64 {
    heap_epoch().load(Ordering::Relaxed)
}
