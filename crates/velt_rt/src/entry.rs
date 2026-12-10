//! The run of a JIT-compiled program in the `velt dev` host (`velt_rt_host` only): its
//! `velt_main`, then the end the host owns, the counters' report.
//!
//! A linked executable's start and end are std's (#2196 M3): its C `main` is a small object the
//! compiler links into every native executable (velt_codegen_cl `entry.rs`), which calls
//! `velt_main`; `velt_main` begins with std's `processStart` and ends with stdout's flush and, in a
//! build with std's checking allocator, its counters and checks (std/lang/hooks/heap.velt). Only
//! the JIT allocates through the runtime, so only its counters are reported here, and only it
//! hands over the process statics (`velt_rt_statics`). Both go once `velt dev` allocates through
//! std's heap hooks, or with the host (M4).

/// Run a JIT program: its `velt_main` (which flushes stdout before it returns,
/// std/lang/hooks/stdout.velt), then the counters' report; returns the exit code.
pub fn run_main(velt_main: extern "C" fn() -> i32) -> i32 {
    let code = velt_main();
    finish(code)
}

/// What happens once `velt_main` returned `code`: the host's leak counters, then the code.
fn finish(code: i32) -> i32 {
    if code == 0 {
        // The leak counters see what the runtime keeps per process as freed (std dropped module
        // state and function properties already: module_blocks.velt, fn_props_env.velt).
        // Otherwise it is kept to the end, as in Node, where nothing runs at exit.
        if crate::str::stats::counting() {
            statics_drop_at_exit();
        }
        crate::str::stats::freeze();
    }
    crate::str::stats::report();
    code
}

/// The program's function releasing what its static atomics hold (`velt_rt_statics`).
static STATICS_DROP: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// `velt_rt_statics(t)` (rt_abi.md "Process statics"): under the JIT, `velt_main` hands over, first
/// thing, the table of its process statics (`statics.rs`; a linked native program hands its table
/// to std's `heapEnd` instead): the generated function that releases the references its static
/// atomics hold (an `Atomic<shared<T> | null>` module constant made with `null`), which the host
/// calls at exit when it drops the module state, for the leak counters.
///
/// # Safety
/// `t` points at a table laid out as [`crate::statics::Statics`], at least `size` bytes, whose
/// addresses live as long as the process.
#[no_mangle]
pub unsafe extern "C" fn velt_rt_statics(t: *const crate::statics::Statics) {
    let drop = crate::statics::drop_fn(t);
    if !drop.is_null() {
        STATICS_DROP.store(drop as *mut (), std::sync::atomic::Ordering::Release);
    }
}

/// At exit, for the leak counters only: the static atomics' references, after the module state.
/// Among them is `velt/sync/epoch`'s registry, whose lists hold the values retired and not yet
/// dropped. A linked program's own end does this (std/lang/hooks/heap_check.velt `blockEnd`).
fn statics_drop_at_exit() {
    let f = STATICS_DROP.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::Acquire);
    if !f.is_null() {
        // SAFETY: stored by `velt_rt_statics` from the table's `extern "C" fn()`.
        let f: extern "C" fn() = unsafe { std::mem::transmute::<*mut (), extern "C" fn()>(f) };
        f();
    }
}
