//! Primitives behind `shared<T>`: reference counts (`velt_rt_rc_*`) and the thread yield of
//! `velt/sync`. The `Mutex<T>` lock is std's (std/lang/hooks/mutex.velt), and so is the
//! `RwLock<T>` lock on a native target (std/lang/hooks/rw_read.velt, rw_write.velt). Atomics
//! (`Atomic<T>`, `shared<int>`'s `add`/`get`/`set`) are instructions the backends emit inline
//! (rt_abi.md "Atomics").
//!
//! All operate on memory owned by generated code (a refcount word), so none of them allocates.

use std::sync::atomic::{fence, AtomicU64, Ordering};

/// Refcounts above this abort (a leak of `isize::MAX` clones is a bug, as in `Arc`).
const MAX_REFCOUNT: u64 = isize::MAX as u64;

/// `shared.clone()`: increment the refcount at `p` (Relaxed, like `Arc::clone`).
#[no_mangle]
pub unsafe extern "C" fn velt_rt_rc_inc(p: *mut u64) {
    let old = AtomicU64::from_ptr(p).fetch_add(1, Ordering::Relaxed);
    if old > MAX_REFCOUNT {
        crate::panic::fatal("reference count overflow");
    }
}

/// Drop one reference: returns 1 if it was the last one (the caller then drops the value and frees
/// the object; an Acquire fence has made every other owner's writes visible), else 0.
#[no_mangle]
pub unsafe extern "C" fn velt_rt_rc_dec(p: *mut u64) -> u8 {
    if AtomicU64::from_ptr(p).fetch_sub(1, Ordering::Release) != 1 {
        return 0;
    }
    fence(Ordering::Acquire);
    1
}

/// Let another thread run on this core (`velt/sync` `Backoff.snooze` once spinning stops
/// paying off): `sched_yield` / `SwitchToThread`. The `Atomic<T>` operations themselves are
/// emitted inline by the backends (`velt_atomic_*`, rt_abi.md "Atomics").
#[no_mangle]
pub extern "C" fn velt_rt_thread_yield() {
    std::thread::yield_now();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refcounts() {
        let mut rc = 1u64;
        unsafe {
            velt_rt_rc_inc(&mut rc);
            assert_eq!(velt_rt_rc_dec(&mut rc), 0);
            assert_eq!(velt_rt_rc_dec(&mut rc), 1);
        }
    }
}
