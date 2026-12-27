//! Room for the files a build keeps open.
//!
//! The build cache keeps the pack files it reads open, up to 64 of a kind, so a build of more than
//! a small program has its 64th file open somewhere in the middle. Linux begins a process with a
//! table for 64 files and makes a larger one when that is full. In a process with several threads
//! that waits until every core has passed through the scheduler (`expand_fdtable`'s
//! `synchronize_rcu`): 12 to 18 ms with 4 cores, for each doubling, in whatever stage opened the file.
//! With one thread there is nothing to wait for.

/// The files the table has room for afterwards, 8 KB of it. bench/chat's server, a build after an
/// edit, has 142 open at most (it waited at 64 and at 128), http_hello 72, a cold `velt cache warm`
/// 60; four kinds of packs come to 256. A usual limit on open files, 1024, allows it.
#[cfg(target_os = "linux")]
const ROOM: libc::rlim_t = 1024;

/// Has the system make this process's table of open files large. To be called before any thread
/// starts. Where it can't be, for a low limit on open files, nothing changes.
pub fn make_room() {
    #[cfg(target_os = "linux")]
    grow();
}

#[cfg(target_os = "linux")]
fn grow() {
    use std::os::fd::AsRawFd;
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a `rlimit` for the call to write.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return;
    }
    let last = limit.rlim_cur.min(ROOM).saturating_sub(1);
    let Ok(file) = std::fs::File::open("/dev/null") else {
        return;
    };
    // The number, or a higher one if it is taken, is this process's alone, and closed again at once.
    // SAFETY: plain system calls on descriptors this function owns.
    unsafe {
        let high = libc::fcntl(file.as_raw_fd(), libc::F_DUPFD_CLOEXEC, last as libc::c_int);
        if high >= 0 {
            libc::close(high);
        }
    }
}
