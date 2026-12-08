//! `VELT_RC_STATS=1`: counts of string reference-count operations, printed to stderr at exit.
//!
//! Only a debug build of the runtime counts (release builds compile every hook to nothing). To
//! measure optimized code, build the program with `--release` and link the debug runtime
//! (`VELT_RT_LIB=<target>/debug/velt_rt.lib`). Report line:
//! `rc stats: retain=<n> release=<n> alloc=<n> free=<n>` — `retain` counts increments (a heap
//! string copied while its source stays alive), `release` decrements of a *shared* buffer (count
//! above 1; dropping the only reference is a plain `free`), `alloc`/`free` heap string buffers
//! (`alloc - free` = buffers still alive at exit). Refcount operations = `retain + release`.
//! `blocks=<allocated>/<freed>` counts every `velt_rt_alloc` / `velt_rt_free` of a non-empty
//! block (objects, array buffers, counted boxes, closure environments), plus the array buffers
//! the runtime hands to compiled code (`VeltBytes`, `VeltStrArray` `from_vec`) or
//! takes back from it (`VeltBytes::take_vec`), since compiled code frees and allocates those as
//! its own blocks: equal numbers at exit mean compiled code freed everything it allocated (leak
//! checks, semantics stage 2); the counts are frozen at a moment when they were equal, or else
//! once no task is left that could make them so ([`freeze`]).

#[cfg(debug_assertions)]
mod counters {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::OnceLock;

    pub static RETAIN: AtomicU64 = AtomicU64::new(0);
    pub static RELEASE: AtomicU64 = AtomicU64::new(0);
    pub static ALLOC: AtomicU64 = AtomicU64::new(0);
    pub static FREE: AtomicU64 = AtomicU64::new(0);
    pub static BLOCKS: super::BlockCount = super::BlockCount::new();

    pub fn enabled() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VELT_RC_STATS").is_some_and(|v| v == "1"))
    }

    pub fn bump(c: &AtomicU64) {
        if enabled() {
            c.fetch_add(1, Relaxed);
        }
    }
}

macro_rules! hook {
    ($name:ident, $counter:ident) => {
        #[inline(always)]
        pub(crate) fn $name() {
            #[cfg(debug_assertions)]
            counters::bump(&counters::$counter);
        }
    };
}

hook!(retain, RETAIN);
hook!(release, RELEASE);
hook!(alloc, ALLOC);
hook!(free, FREE);
/// A block was allocated (`velt_rt_alloc`, or an array buffer handed to compiled code).
#[inline(always)]
pub(crate) fn block_alloc() {
    #[cfg(debug_assertions)]
    if counters::enabled() {
        counters::BLOCKS.alloc();
    }
}

/// A block was freed (`velt_rt_free`, or an array buffer taken back from compiled code).
#[inline(always)]
pub(crate) fn block_free() {
    #[cfg(debug_assertions)]
    if counters::enabled() {
        counters::BLOCKS.free();
    }
}

/// The `blocks=<allocated>/<freed>` counts, which [`freeze`] freezes at exit.
///
/// Tasks still running when `main` returns go on allocating and freeing while the count is
/// taken, so allocated and freed numbers read one after the other were no count of any one
/// moment: a straggler that allocated its result between the two reads (or between the check
/// that found them equal and the report) showed up as a leak now and then (#804). The counts
/// therefore change together under one lock, and once frozen they stay as they were: blocks a
/// straggler allocates after a moment when every block was freed are neither leaked by compiled
/// code nor part of the count (the process ends with that task).
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub(crate) struct BlockCount(std::sync::Mutex<Blocks>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub(crate) struct Blocks {
    pub allocated: u64,
    pub freed: u64,
    frozen: bool,
}

#[cfg_attr(not(debug_assertions), allow(dead_code))]
impl BlockCount {
    pub(crate) const fn new() -> Self {
        Self(std::sync::Mutex::new(Blocks {
            allocated: 0,
            freed: 0,
            frozen: false,
        }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Blocks> {
        // The counts are plain numbers: a panic while holding the lock leaves them consistent.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn alloc(&self) {
        let mut b = self.lock();
        if !b.frozen {
            b.allocated += 1;
        }
    }

    pub(crate) fn free(&self) {
        let mut b = self.lock();
        if !b.frozen {
            b.freed += 1;
        }
    }

    /// The counts now (frozen ones once [`Self::freeze`] returned).
    pub(crate) fn get(&self) -> Blocks {
        *self.lock()
    }

    /// Freeze the counts as they are now: what is allocated or freed after is not counted.
    pub(crate) fn freeze(&self) {
        self.lock().frozen = true;
    }
}

/// Whether the counters are on (debug runtime with `VELT_RC_STATS=1`).
// velt_rt_wasm compiles this file too and has no module state to drop.
#[allow(dead_code)]
pub(crate) fn counting() -> bool {
    #[cfg(debug_assertions)]
    return counters::enabled();
    #[cfg(not(debug_assertions))]
    false
}

/// Before [`report`], after `main` returned normally (debug runtime with `VELT_RC_STATS=1`
/// only): freeze the block counts ([`BlockCount`]). The executor in Velt ended every task before
/// `velt_main` returned (std/lang/hooks/sched_end.velt), so nothing is waited for; a worker still
/// running allocates after this uncounted.
pub fn freeze() {
    #[cfg(debug_assertions)]
    if counters::enabled() {
        counters::BLOCKS.freeze();
    }
}

/// Print the counters (debug runtime with `VELT_RC_STATS=1` only). Called at process exit.
pub fn report() {
    #[cfg(debug_assertions)]
    if counters::enabled() {
        use counters::*;
        use std::sync::atomic::Ordering::Relaxed;
        let blocks = BLOCKS.get();
        eprintln!(
            "rc stats: retain={} release={} alloc={} free={} blocks={}/{}",
            RETAIN.load(Relaxed),
            RELEASE.load(Relaxed),
            ALLOC.load(Relaxed),
            FREE.load(Relaxed),
            blocks.allocated,
            blocks.freed,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::BlockCount;

    fn counts(c: &BlockCount) -> (u64, u64) {
        let b = c.get();
        (b.allocated, b.freed)
    }

    /// #804: a worker still running after `main` returned allocated its result between the moment
    /// the counts were taken and the report, which then showed a leak.
    #[test]
    fn a_straggler_allocating_after_the_freeze_is_not_a_leak() {
        let c = BlockCount::new();
        c.alloc();
        c.free();
        c.freeze();
        // The straggler finishes now: it allocates its result, and the process exits before
        // anything frees it.
        c.alloc();
        assert_eq!(counts(&c), (1, 1));
        c.free();
        assert_eq!(counts(&c), (1, 1));
    }

    #[test]
    fn a_leak_is_counted_and_frozen() {
        let c = BlockCount::new();
        c.alloc();
        c.freeze();
        c.alloc();
        c.free();
        assert_eq!(counts(&c), (1, 0));
    }

    #[test]
    fn counts_change_until_frozen() {
        let c = BlockCount::new();
        c.alloc();
        c.alloc();
        c.free();
        assert_eq!(counts(&c), (2, 1));
    }
}
