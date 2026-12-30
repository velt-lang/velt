//! For measuring only: the instructions this process has run in its own code, all its threads together
//! (Linux on x86-64, with `VELT_SEMA_COUNT` set). Not for `main`.

use std::sync::atomic::{AtomicI32, Ordering};

static FILE: AtomicI32 = AtomicI32::new(-1);

extern "C" {
    fn syscall(number: i64, ...) -> i64;
    fn read(file: i32, to: *mut u64, bytes: usize) -> isize;
}

/// Starts to count, while there is one thread: those it starts are counted with it.
pub fn open() {
    if std::env::var_os("VELT_SEMA_COUNT").is_none() {
        return;
    }
    // `perf_event_attr` as its first version has it: the hardware's count of instructions (1), inherited by
    // new threads, without the kernel's and the hypervisor's.
    let what: [u64; 8] = [64 << 32, 1, 0, 0, 0, 1 << 1 | 1 << 5 | 1 << 6, 0, 0];
    // SAFETY: `perf_event_open(&what, this process, any processor, no group, close on exec)`; `what` has the
    // size it says.
    let file = unsafe { syscall(298, what.as_ptr(), 0i64, -1i64, -1i64, 8i64) };
    if file < 0 {
        eprintln!("velt-sema: the instructions can't be counted");
        return;
    }
    FILE.store(file as i32, Ordering::Relaxed);
}

/// How many so far; `None` where they aren't counted.
pub fn now() -> Option<u64> {
    let file = FILE.load(Ordering::Relaxed);
    let mut n = 0;
    // SAFETY: a count is 8 bytes, and `n` has them.
    (file >= 0 && unsafe { read(file, &mut n, 8) } == 8).then_some(n)
}
