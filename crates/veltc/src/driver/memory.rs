//! The compiler's memory at the end of each stage, for `velt build --timings`: the resident set
//! and its peak so far (the peak as mimalloc, `velt`'s allocator (lib.rs), reports it, and on
//! Windows the OS). A stage that keeps an earlier stage's data alive shows as a resident set that
//! does not go down after it.

use std::sync::{Arc, Mutex};

/// The order in which the stages ended and their data was freed: what bounds the compiler's
/// memory is which data is still alive in which stage (each stage's end is its name, each freed
/// value the name [`Noted`] was given).
#[derive(Clone, Debug, Default)]
pub struct Lifetimes(Arc<Mutex<Vec<&'static str>>>);

impl Lifetimes {
    pub(crate) fn push(&self, event: &'static str) {
        if let Ok(mut events) = self.0.lock() {
            events.push(event);
        }
    }

    /// The events so far, in order.
    pub fn events(&self) -> Vec<&'static str> {
        self.0.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

/// A stage's output that notes in [`Lifetimes`] when it is freed.
pub(crate) struct Noted<T> {
    value: T,
    freed: &'static str,
    log: Lifetimes,
}

impl<T> Noted<T> {
    pub(crate) fn new(value: T, freed: &'static str, log: &Lifetimes) -> Self {
        let log = log.clone();
        Noted { value, freed, log }
    }
}

impl<T> std::ops::Deref for Noted<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> std::ops::DerefMut for Noted<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T> Drop for Noted<T> {
    fn drop(&mut self) {
        self.log.push(self.freed);
    }
}

/// Gives the memory of freed blocks back to the system, after a stage freed a program: the
/// allocator (mimalloc) keeps it for this thread's next blocks, and what other threads freed of
/// this thread's blocks it finds only when this thread looks. Without this the next stage's
/// memory comes on top of what the stages before it no longer use.
pub(crate) fn give_back() {
    extern "C" {
        fn mi_collect(force: bool);
    }
    // SAFETY: frees nothing that is in use; any thread may call it.
    unsafe { mi_collect(true) }
}

/// mimalloc's `mi_option_purge_delay`: how many milliseconds a freed page waits before it goes back
/// to the system.
const PURGE_DELAY: i32 = 15;

/// Freed pages go back to the system after 100 ms from here on, not mimalloc's second: code
/// generation frees the lowered program while other threads allocate its code, and is over in
/// about a second itself. `MIMALLOC_PURGE_DELAY` still decides where it is set.
pub(crate) fn give_back_sooner() {
    extern "C" {
        fn mi_option_set_default(option: i32, value: std::ffi::c_long);
    }
    // SAFETY: sets a number the allocator reads; any thread may call it.
    unsafe { mi_option_set_default(PURGE_DELAY, 100) }
}

/// The end of a stage's line in `--timings`: the CPU time the stage took (`cpu`: the process's
/// threads and the children it waited for, such as clang and the linker; against the stage's
/// wall clock, how many cores it kept busy) and the memory at its end, if they were read.
pub(crate) fn line_end(reading: Option<Reading>, cpu: Option<std::time::Duration>) -> String {
    let cpu = cpu.map(|c| format!("cpu {:.0} ms", c.as_secs_f64() * 1e3));
    match (reading, cpu) {
        (Some(r), Some(c)) => format!("  ({c}, {})\n", render(r)),
        (Some(r), None) => format!("  ({})\n", render(r)),
        (None, Some(c)) => format!("  ({c})\n"),
        (None, None) => "\n".to_string(),
    }
}

/// What the process had used at some moment.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Before {
    /// Its CPU time ([`Reading::cpu`]).
    pub(crate) cpu: std::time::Duration,
    /// How many times it had checked a whole program.
    pub(crate) rounds: usize,
}

impl Before {
    pub(crate) fn now() -> Before {
        Before {
            cpu: read().and_then(|r| r.cpu).unwrap_or_default(),
            rounds: velt_sema::check_rounds(),
        }
    }
}

/// One reading: `(resident, peak resident)` in bytes, `None` where the OS does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub rss: usize,
    pub peak: usize,
    /// The CPU time the process has used so far ([`cpu_time`]).
    pub cpu: Option<std::time::Duration>,
}

/// Windows: `(working set, peak working set)` from kernel32's `K32GetProcessMemoryInfo`, which
/// loads no library (`mi_process_info` loads `psapi.dll` on its first call, which can hang on
/// the loader lock).
#[cfg(windows)]
fn counters() -> Option<(usize, usize)> {
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        rest: [usize; 6],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    let mut c = ProcessMemoryCounters::default();
    let cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    c.cb = cb;
    // SAFETY: `c` is a properly sized out buffer and `cb` says its size.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, cb) };
    (ok != 0).then_some((c.working_set_size, c.peak_working_set_size))
}

/// Windows: the peak working set.
#[cfg(windows)]
fn os_peak() -> Option<usize> {
    counters().map(|c| c.1)
}

/// Windows: the working set.
#[cfg(windows)]
fn os_rss() -> Option<usize> {
    counters().map(|c| c.0)
}

/// Linux: the second field of `/proc/self/statm` (resident pages).
#[cfg(target_os = "linux")]
fn os_rss() -> Option<usize> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: usize = statm.split_whitespace().nth(1)?.parse().ok()?;
    // SAFETY: a plain query.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(page).ok().map(|p| pages * p)
}

/// macOS: `task_info(MACH_TASK_BASIC_INFO)`.
#[cfg(target_os = "macos")]
fn os_rss() -> Option<usize> {
    #[allow(deprecated)] // libc points to the mach2 crate; these bindings are still correct
    // SAFETY: `info` is a properly sized out buffer for this flavor; `count` says its size.
    unsafe {
        let mut info: libc::mach_task_basic_info = std::mem::zeroed();
        let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
        let r = libc::task_info(
            libc::mach_task_self(),
            libc::MACH_TASK_BASIC_INFO,
            &mut info as *mut libc::mach_task_basic_info as libc::task_info_t,
            &mut count,
        );
        (r == libc::KERN_SUCCESS).then_some(info.resident_size as usize)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn os_rss() -> Option<usize> {
    None
}

/// The peak resident set as mimalloc, the compiler's allocator, reports it.
#[cfg(not(windows))]
fn os_peak() -> Option<usize> {
    extern "C" {
        fn mi_process_info(
            elapsed_msecs: *mut usize,
            user_msecs: *mut usize,
            system_msecs: *mut usize,
            current_rss: *mut usize,
            peak_rss: *mut usize,
            current_commit: *mut usize,
            peak_commit: *mut usize,
            page_faults: *mut usize,
        );
    }
    let mut peak = 0usize;
    let null = std::ptr::null_mut();
    // SAFETY: mimalloc writes only the outputs that are not null.
    unsafe { mi_process_info(null, null, null, null, &mut peak, null, null, null) };
    Some(peak)
}

/// The process's resident set and its peak now.
pub fn read() -> Option<Reading> {
    let peak = os_peak().unwrap_or(0);
    // The resident set as the OS counts it (mimalloc's current figure is its committed memory
    // on some systems).
    let rss = os_rss().unwrap_or(0);
    (rss > 0).then_some(Reading {
        rss,
        peak: peak.max(rss),
        cpu: cpu_time(),
    })
}

/// The CPU time (user and system) of this process's threads and of the children it waited for.
#[cfg(unix)]
fn cpu_time() -> Option<std::time::Duration> {
    let of = |who| {
        // SAFETY: `usage` is a properly sized out buffer for `getrusage`.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: a plain query into `usage`.
        let ok = unsafe { libc::getrusage(who, &mut usage) } == 0;
        let time = |t: libc::timeval| {
            std::time::Duration::from_secs(t.tv_sec.max(0) as u64)
                + std::time::Duration::from_micros(t.tv_usec.max(0) as u64)
        };
        ok.then(|| time(usage.ru_utime) + time(usage.ru_stime))
    };
    Some(of(libc::RUSAGE_SELF)? + of(libc::RUSAGE_CHILDREN)?)
}

#[cfg(not(unix))]
fn cpu_time() -> Option<std::time::Duration> {
    None
}

/// `rss 812 MB, peak 900 MB` (whole megabytes).
pub fn render(r: Reading) -> String {
    let mb = |b: usize| (b + (1 << 19)) >> 20;
    format!("rss {} MB, peak {} MB", mb(r.rss), mb(r.peak))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_resident_set_within_its_peak() {
        let r = read().expect("the OS reports the resident set");
        assert!(r.rss > 0 && r.peak >= r.rss, "{r:?}");
        assert_eq!(
            render(Reading {
                rss: 3 << 20,
                peak: (5 << 20) + (1 << 19),
                cpu: None,
            }),
            "rss 3 MB, peak 6 MB"
        );
    }

    /// The memory the system charges this process with.
    #[cfg(not(target_os = "macos"))]
    fn charged() -> usize {
        read().expect("the OS reports the resident set").rss
    }

    /// The memory the system charges this process with: on macOS its footprint
    /// (`task_info(TASK_VM_INFO)`). mimalloc gives pages back there with `MADV_FREE_REUSABLE`: they
    /// leave the footprint at once, but the resident set counts them until the system takes them
    /// for something else.
    #[cfg(target_os = "macos")]
    fn charged() -> usize {
        const TASK_VM_INFO: libc::task_flavor_t = 22;
        /// `struct task_vm_info` up to and including `phys_footprint` (`TASK_VM_INFO_REV1_COUNT`),
        /// which is its last eight bytes here.
        const WORDS: usize = 38;
        let mut info = [0u32; WORDS];
        let mut count = WORDS as libc::mach_msg_type_number_t;
        #[allow(deprecated)] // libc points to the mach2 crate; these bindings are still correct
        // SAFETY: `info` has room for the `count` words the call may write.
        let r = unsafe {
            libc::task_info(
                libc::mach_task_self(),
                TASK_VM_INFO,
                info.as_mut_ptr().cast(),
                &mut count,
            )
        };
        assert!(
            r == libc::KERN_SUCCESS && count as usize >= WORDS,
            "task_info: {r}, {count}"
        );
        info[WORDS - 2] as usize | (info[WORDS - 1] as usize) << 32
    }

    /// What a stage freed goes back to the system when it ends, not a second later. (Other tests
    /// of this process may allocate at the same time, but not half of this.)
    #[test]
    fn freed_blocks_go_back_to_the_system() {
        let blocks: Vec<Box<[u8; 1000]>> = (0..200_000).map(|_| Box::new([1; 1000])).collect();
        let held = charged();
        drop(blocks);
        give_back();
        let left = charged();
        assert!(left + (100 << 20) < held, "{left} of {held} bytes left");
    }

    /// The option set by number is the delay: its default is mimalloc's second, and no other
    /// option's is.
    #[test]
    fn the_purge_delay_is_the_option_set() {
        extern "C" {
            fn mi_option_get(option: i32) -> std::ffi::c_long;
        }
        // SAFETY: reads a number.
        let delay = || unsafe { mi_option_get(PURGE_DELAY) };
        if std::env::var_os("MIMALLOC_PURGE_DELAY").is_some() {
            return;
        }
        // 100 when a build of another test came first.
        assert!([1000, 100].contains(&delay()), "{}", delay());
        give_back_sooner();
        assert_eq!(delay(), 100);
    }
}
