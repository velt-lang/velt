//! Primitives behind `shared<T>` (rt_abi_async.md §9): reference counts. The WebAssembly runtime
//! runs one thread, so these are plain memory operations. A `Mutex`'s and an `RwLock`'s locks and
//! read mode are std's, as natively (std/lang/hooks/mutex.velt, rw_read.velt, read_mode.velt).

/// `shared.clone()`: increment the refcount at `p`.
#[no_mangle]
pub unsafe extern "C" fn velt_rt_rc_inc(p: *mut u64) {
    *p = (*p)
        .checked_add(1)
        .unwrap_or_else(|| crate::panic::fatal("reference count overflow"));
}

/// Drop one reference: 1 if it was the last one (the caller drops and frees), else 0.
#[no_mangle]
pub unsafe extern "C" fn velt_rt_rc_dec(p: *mut u64) -> u8 {
    *p -= 1;
    u8::from(*p == 0)
}

/// `velt_rt_thread_yield`: one thread, nothing to yield to.
#[no_mangle]
pub extern "C" fn velt_rt_thread_yield() {}

/// `velt_rt_statics` (rt_abi.md "Process statics"): the WebAssembly runtime has no leak counters,
/// so the drop function goes unused; the position cache takes std's epoch as the native runtime's
/// does.
///
/// # Safety
/// As `velt_rt`'s: `t` is a table laid out as `Statics`, its addresses living as long as the
/// process.
#[no_mangle]
pub unsafe extern "C" fn velt_rt_statics(t: *const crate::statics::Statics) {
    let (_, epoch) = crate::statics::fields(t);
    if !epoch.is_null() {
        crate::str::use_epoch(epoch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        let mut rc = 1u64;
        unsafe {
            velt_rt_rc_inc(&mut rc);
            assert_eq!(velt_rt_rc_dec(&mut rc), 0);
            assert_eq!(velt_rt_rc_dec(&mut rc), 1);
        }
    }
}
