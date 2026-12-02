//! Primitives behind `shared<T>`: the thread yield of `velt/sync`. The `Mutex<T>` lock is std's
//! (std/lang/hooks/mutex.velt), and so is the `RwLock<T>` lock on a native target
//! (std/lang/hooks/rw_read.velt, rw_write.velt). Atomics (`Atomic<T>`, `shared<int>`'s
//! `add`/`get`/`set`) and reference counts (velt_vir `glue/rc.rs`) are instructions the backends
//! emit inline (rt_abi.md "Atomics").

/// Let another thread run on this core (`velt/sync` `Backoff.snooze` once spinning stops
/// paying off): `sched_yield` / `SwitchToThread`. The `Atomic<T>` operations themselves are
/// emitted inline by the backends (`velt_atomic_*`, rt_abi.md "Atomics").
#[no_mangle]
pub extern "C" fn velt_rt_thread_yield() {
    std::thread::yield_now();
}
