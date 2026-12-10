//! Primitives behind `shared<T>` (rt_abi_async.md §9): reference counts are instructions (velt_vir
//! `glue/rc.rs`), and a `Mutex`'s and an `RwLock`'s locks and read mode are std's, as natively
//! (std/lang/hooks/mutex.velt, rw_read.velt, read_mode.velt). What is left here is the process
//! statics' table.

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
