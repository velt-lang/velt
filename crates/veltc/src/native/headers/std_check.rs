//! std's own C declarations against the C library's headers (`velt native headers --std`): std
//! has no package.velt, so the headers are listed here.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Mutex;

use velt_common::{Diagnostics, FileId, SourceMap};
use velt_sema::hir;

use super::{check_library, decl_of, zig_target, LibraryHeaders};

/// The C library headers std's `declare c("c")` functions are checked against (std has no
/// package.velt to list them in), per target: `velt native headers --std` reads them. Windows
/// targets load none of std's POSIX declarations (the `#fd-system` variant there declares
/// nothing), only the C library's memory and string functions and `errno`'s location
/// (velt/ffi's `#errno-location`), and after `<windows.h>` kernel32's process counters
/// (`<psapi.h>`, std/process/memory_win32.velt) and velt/os' CPUs, memory and uptime
/// (std/os/machine_win32.velt: `<windows.h>`, and `<winternl.h>` for `NtQuerySystemInformation`);
/// `<unwind.h>` has the Itanium unwinder's
/// `_Unwind_RaiseException` (std/lang/hooks/unwind_itanium.velt); the socket headers
/// (`<sys/socket.h>`, `<netdb.h>`, `<arpa/inet.h>`, and `<strings.h>` for `bcopy`) have velt/net's
/// calls (std/net/calls_posix.velt); `<dirent.h>` has velt/fs's directories (std/fs/fd/dirs.velt),
/// and `<stdio.h>` its `rename` (std/fs/paths/posix.velt).
/// On Windows `<winternl.h>` has ntdll's `NtCreateFile` and `RtlNtStatusToDosError`
/// (std/fs/tree/win_remove.velt). `<sys/random.h>` has the OS generator's calls (`getrandom` on
/// Linux, `getentropy` on macOS: std/lang/random/os_linux.velt, os_darwin.velt), `<bcrypt.h>`
/// Windows' `BCryptGenRandom` (os_win32.velt). `<sys/utsname.h>` and `<sys/resource.h>` have
/// velt/os' `uname` and velt/process' `getrusage` (std/os/posix.velt).
/// On Windows `<winsock2.h>` and `<ws2tcpip.h>` (before `<windows.h>`, which would include the old
/// `<winsock.h>` otherwise) have velt/net's Winsock calls (std/net/calls_win32.velt, the AFD
/// reactor's, std/lang/hooks/reactor_afd.velt), `<io.h>` the C library's `_write`
/// (os_win32.velt) and `<time.h>` its `clock` (word_wait_win32.velt). On Linux `<sys/auxv.h>` has
/// `getauxval` (std/lang/cpu/arm_linux.velt); on macOS `<mach-o/dyld.h>` has
/// `_NSGetExecutablePath` (std/process/args_darwin.velt).
fn std_headers(target: &str) -> Vec<&'static str> {
    if target.contains("-windows") {
        return vec![
            "<errno.h>",
            "<stdlib.h>",
            "<string.h>",
            "<io.h>",
            "<time.h>",
            "<winsock2.h>",
            "<ws2tcpip.h>",
            "<windows.h>",
            "<winternl.h>",
            "<psapi.h>",
            "<bcrypt.h>",
        ];
    }
    let mut headers = vec![
        "<arpa/inet.h>",
        "<dirent.h>",
        "<errno.h>",
        "<fcntl.h>",
        "<netdb.h>",
        "<poll.h>",
        "<pthread.h>",
        "<sched.h>",
        "<signal.h>",
        "<spawn.h>",
        "<stdio.h>",
        "<stdlib.h>",
        "<string.h>",
        "<strings.h>",
        "<sys/mman.h>",
        "<sys/random.h>",
        "<sys/resource.h>",
        "<sys/socket.h>",
        "<sys/stat.h>",
        "<sys/utsname.h>",
        "<sys/wait.h>",
        "<time.h>",
        "<unistd.h>",
        "<unwind.h>",
    ];
    // The reactors' (std/lang/hooks/reactor_kqueue.velt, reactor_epoll.velt), and on macOS
    // velt/os' (`sysctlbyname`, std/os/sys_darwin.velt; Mach's `host_processor_info`,
    // `host_statistics` and `vm_deallocate`, machine_darwin.velt) and velt/process' (`_NSGetEnviron`,
    // std/process/env_darwin.velt); on Linux velt/fs' `fstatfs` (std/fs/whole/pseudo_linux.velt).
    if target.contains("-apple-") {
        headers.extend([
            "<crt_externs.h>",
            "<mach-o/dyld.h>",
            "<mach/mach.h>",
            "<sys/event.h>",
            "<sys/sysctl.h>",
        ]);
    } else if target.contains("-linux") {
        headers.extend([
            "<sys/auxv.h>",
            "<sys/epoll.h>",
            "<sys/eventfd.h>",
            "<sys/vfs.h>",
        ]);
    }
    headers
}

/// The macros std's C calls are declared with on `target`: Linux's C libraries declare
/// `accept4` and `pipe2` (the epoll reactor's, std/lang/hooks/reactor_epoll.velt) and
/// `sched_getaffinity` (velt/os', std/os/sys_linux.velt) with `_GNU_SOURCE` only.
fn std_defines(target: &str) -> Vec<(String, String)> {
    match target.contains("-linux") {
        true => vec![("_GNU_SOURCE".into(), "1".into())],
        false => Vec::new(),
    }
}

/// The std files whose `declare c("c")` functions are checked, relative to std's root: every file
/// whose C functions some target's build of std reaches (#3022), except mimalloc's callers
/// (heap_mimalloc.velt, heap_check_bytes.velt, heap_check_state.velt: `mi_*` has no C library
/// header) and out_atexit.velt (`__cxa_atexit`, the C++ ABI's, in no C header). A file no target
/// reaches is not listed, as it would check nothing (`std_c_files_never_met` fails the check).
/// Android's variants (`*_android.velt`) are not listed either: zig, whose headers these are, has none of
/// bionic's.
/// A file leaves the list only when it no longer declares C functions or no build reaches it.
const CHECKED: &[&str] = &[
    "dev/handover_posix.velt",
    "dev/handover_win32.velt",
    "dev/pipe_win32.velt",
    "dev/stop_win32.velt",
    "ffi/c_library/linux.velt",
    "ffi/errno_darwin.velt",
    "ffi/read.velt",
    "fs/fd/darwin.velt",
    "fs/fd/dirs.velt",
    "fs/fd/linux.velt",
    "fs/fd/posix.velt",
    "fs/mapped_part.velt",
    "fs/mapped_posix.velt",
    "fs/mapped_win32.velt",
    "fs/paths/copy_range_linux.velt",
    "fs/paths/darwin.velt",
    "fs/paths/linux.velt",
    "fs/paths/posix.velt",
    "fs/paths/win32.velt",
    "fs/stream_os/posix.velt",
    "fs/tree/order.velt",
    "fs/tree/win32.velt",
    "fs/tree/win_handle.velt",
    "fs/tree/win_remove.velt",
    "fs/whole/pseudo_linux.velt",
    "fs/whole/read_all.velt",
    "fs/whole/win_calls.velt",
    "lang/bytes/move_c.velt",
    "lang/cpu/arm_darwin.velt",
    "lang/cpu/arm_linux.velt",
    "lang/cpu/arm_win32.velt",
    "lang/cpu/check.velt",
    "lang/hooks/clock_darwin.velt",
    "lang/hooks/clock_linux.velt",
    "lang/hooks/clock_win32.velt",
    "lang/hooks/cpu_limit_linux.velt",
    "lang/hooks/exit_c.velt",
    "lang/hooks/exit_win32.velt",
    "lang/hooks/fn_props_env.velt",
    "lang/hooks/futex_linux.velt",
    "lang/hooks/heap_check_guard_posix.velt",
    "lang/hooks/heap_check_guard_win32.velt",
    "lang/hooks/heap_check_os_posix.velt",
    "lang/hooks/heap_check_os_win32.velt",
    "lang/hooks/inspect_layout_keep_native.velt",
    "lang/hooks/lasting_c.velt",
    "lang/hooks/mem_raw.velt",
    "lang/hooks/os_posix.velt",
    "lang/hooks/os_win32.velt",
    "lang/hooks/out_darwin.velt",
    "lang/hooks/out_linux.velt",
    "lang/hooks/out_mem_c.velt",
    "lang/hooks/out_posix.velt",
    "lang/hooks/out_win32.velt",
    "lang/hooks/pid_posix.velt",
    "lang/hooks/pid_win32.velt",
    "lang/hooks/process_start_posix.velt",
    "lang/hooks/reactor_afd.velt",
    "lang/hooks/reactor_afd_poll.velt",
    "lang/hooks/reactor_epoll.velt",
    "lang/hooks/reactor_kqueue.velt",
    "lang/hooks/sched_io_write.velt",
    "lang/hooks/sched_signal.velt",
    "lang/hooks/stack_darwin.velt",
    "lang/hooks/stack_linux.velt",
    "lang/hooks/stack_win32.velt",
    "lang/hooks/stdout_block.velt",
    "lang/hooks/stdout_buffer.velt",
    "lang/hooks/stdout_threads.velt",
    "lang/hooks/thread_end_darwin.velt",
    "lang/hooks/thread_end_linux.velt",
    "lang/hooks/thread_end_win32.velt",
    "lang/hooks/thread_name_darwin.velt",
    "lang/hooks/thread_name_linux.velt",
    "lang/hooks/thread_name_win32.velt",
    "lang/hooks/thread_posix.velt",
    "lang/hooks/thread_win32.velt",
    "lang/hooks/ulock_darwin.velt",
    "lang/hooks/uncaught_posix.velt",
    "lang/hooks/uncaught_win32.velt",
    "lang/hooks/unwind_itanium.velt",
    "lang/hooks/unwind_seh.velt",
    "lang/hooks/wait_win32.velt",
    "lang/hooks/weak_os_posix.velt",
    "lang/hooks/weak_os_win32.velt",
    "lang/hooks/word_wait_darwin.velt",
    "lang/hooks/word_wait_win32.velt",
    "lang/hooks/xfer_mem_c.velt",
    "lang/random/os_darwin.velt",
    "lang/random/os_linux.velt",
    "lang/random/os_win32.velt",
    "lang/symbol/record_mem.velt",
    "math/nat_mem.velt",
    "net/calls_posix.velt",
    "net/calls_win32.velt",
    "net/fd_addr.velt",
    "net/fd_io.velt",
    "net/sys_win32.velt",
    "net/udp/udp_sched.velt",
    "os/machine_darwin.velt",
    "os/machine_win32.velt",
    "os/names_win32.velt",
    "os/posix.velt",
    "os/sys_darwin.velt",
    "os/sys_linux.velt",
    "os/sys_win32.velt",
    "os/win_registry.velt",
    "os/winsock_win32.velt",
    "process/args_darwin.velt",
    "process/args_keep.velt",
    "process/args_linux.velt",
    "process/args_posix.velt",
    "process/args_text.velt",
    "process/args_win32.velt",
    "process/child/child_win32.velt",
    "process/child/command_line_win32.velt",
    "process/child/exec_sync_win32.velt",
    "process/child/exit_win32.velt",
    "process/child/handle_list_win32.velt",
    "process/child/pipes_win32.velt",
    "process/child/spawn_win32.velt",
    "process/child/sync_io_win32.velt",
    "process/child/sync_pipe_win32.velt",
    "process/cwd_win32.velt",
    "process/env_darwin.velt",
    "process/env_linux.velt",
    "process/env_posix.velt",
    "process/env_table.velt",
    "process/env_win32.velt",
    "process/full_path_win32.velt",
    "process/memory_darwin.velt",
    "process/memory_linux.velt",
    "process/memory_win32.velt",
    "process/stdin_buffer.velt",
    "process/stdin_posix.velt",
    "process/stdin_win32.velt",
    "process/tty_posix.velt",
    "process/tty_win32.velt",
    "sync/yield_posix.velt",
    "sync/yield_win32.velt",
    "time/localtime_posix.velt",
    "time/localtime_win32.velt",
    "time/zone_id_posix.velt",
];

/// The std files [`CHECKED`] would list but that only macOS and Linux builds reach: child
/// processes on the executor's reactor (std/process/child/child_posix.velt, which the hook module
/// child_reactor.velt loads through `#child-os` everywhere but on Windows, and the files it
/// imports), so their POSIX calls are checked against macOS's and Linux's headers only. Sorted,
/// each file once, as `CHECKED`.
const CHECKED_POSIX: &[&str] = &[
    "process/child/child_posix.velt",
    "process/child/child_record.velt",
    "process/child/exec_sync_posix.velt",
    "process/child/spawn_open_darwin.velt",
    "process/child/spawn_open_linux.velt",
    "process/child/spawn_posix.velt",
];

/// C functions std calls that no public header declares, each with why std calls it anyway. The
/// check skips exactly these names. Keep it short: an entry is a function std needs and the
/// platform ships, but only in a private header.
const NO_PUBLIC_HEADER: &[(&str, &str)] = &[
    // macOS's futex (std/lang/hooks/ulock_darwin.velt's wait and wake): in libSystem, declared
    // only by xnu's bsd/sys/ulock.h, which the SDK doesn't ship. libc++ and Rust's std call it
    // the same way.
    (
        "__ulock_wait",
        "macOS's futex wait, declared in xnu's bsd/sys/ulock.h only",
    ),
    (
        "__ulock_wake",
        "macOS's futex wake, declared in xnu's bsd/sys/ulock.h only",
    ),
    // ntdll's, documented in the driver kit (ntifs.h), not in the SDK: cancels one AFD poll
    // request (std/lang/hooks/reactor_afd_poll.velt), as mio and libuv do.
    (
        "NtCancelIoFileEx",
        "ntdll's cancel of one I/O request, declared in the driver kit's ntifs.h only",
    ),
    // ntdll's timer resolution, which winmm's `timeBeginPeriod` calls (std/lang/hooks/
    // wait_win32.velt `fineTimers`), so std needs no winmm library: undocumented.
    (
        "NtSetTimerResolution",
        "ntdll's timer resolution, behind winmm's timeBeginPeriod; undocumented",
    ),
    // ntdll's: whether the process is exiting, for the leak check's report at exit
    // (std/lang/hooks/heap_check_os_win32.velt, out_exit_win32.velt): undocumented.
    (
        "RtlDllShutdownInProgress",
        "ntdll's: whether the process is exiting; undocumented",
    ),
];

/// C functions whose C types differ between the C libraries of one OS, so that no one
/// declaration matches both: each is skipped on the targets whose names contain the second part,
/// with why std's declaration is right there too. Keep it short.
const DIFFERS_PER_LIBC: &[(&str, &str, &str)] = &[
    // std/lang/hooks/stack_linux.velt passes the thread only from `pthread_self` to
    // `pthread_getattr_np`.
    (
        "pthread_self",
        "-musl",
        "musl's `pthread_t` is a pointer, glibc's an `unsigned long`: one 64-bit word either way",
    ),
    (
        "pthread_getattr_np",
        "-musl",
        "takes the `pthread_t` `pthread_self` gave, as there",
    ),
    // std/lang/hooks/thread_name_linux.velt names and reads the calling thread, given by
    // `pthread_self` as above.
    (
        "pthread_setname_np",
        "-musl",
        "takes the `pthread_t` `pthread_self` gave, as there",
    ),
    (
        "pthread_getname_np",
        "-musl",
        "takes the `pthread_t` `pthread_self` gave, as there",
    ),
];

/// `file` (std at `root`) is one [`CHECKED`] lists, or, on a target other than Windows (`windows`
/// false), one [`CHECKED_POSIX`] lists.
fn is_checked(sm: &SourceMap, root: &Path, file: FileId, windows: bool) -> bool {
    let path = &sm.get(file).path;
    // The loader's path and `root` may reach std differently (a symlinked temporary directory).
    let rel = match path.strip_prefix(root) {
        Ok(rel) => rel.to_path_buf(),
        Err(_) => match (path.canonicalize(), root.canonicalize()) {
            (Ok(path), Ok(root)) => match path.strip_prefix(&root) {
                Ok(rel) => rel.to_path_buf(),
                Err(_) => return false,
            },
            _ => return false,
        },
    };
    let rel = rel.to_string_lossy().replace('\\', "/");
    let listed =
        CHECKED.contains(&rel.as_str()) || (!windows && CHECKED_POSIX.contains(&rel.as_str()));
    if listed {
        MET.lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(rel.clone());
    }
    listed
}

/// The listed files ([`CHECKED`], [`CHECKED_POSIX`]) whose C declarations a check in this
/// process met, on any target: `velt native headers --std` checks every target in one process,
/// then [`never_met`] names the listed files none of them loaded.
static MET: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The files [`CHECKED`] or [`CHECKED_POSIX`] lists that no check in this process met: no
/// target's build loads them (an `index.velt` that stopped importing one, a `#name` variant
/// renamed), so the list would check nothing there without a word.
pub fn never_met() -> Vec<&'static str> {
    let met = MET.lock().unwrap_or_else(|e| e.into_inner());
    (CHECKED.iter().chain(CHECKED_POSIX))
        .filter(|f| !met.contains(**f))
        .copied()
        .collect()
}

/// Check std's own C declarations (those in `std_files` that [`CHECKED`] lists, and on a target
/// other than Windows [`CHECKED_POSIX`]; std at `root`) against the C library's headers
/// ([`std_headers`]) for `target`, as a package's are: `velt native headers --std`, with zig.
/// Builds take them as checked. Nothing is remembered for a record: std has none.
pub fn check_std(
    p: &hir::Program,
    sm: &SourceMap,
    root: &Path,
    std_files: &HashSet<FileId>,
    target: &str,
    diags: &mut Diagnostics,
) {
    let mut decls = vec![];
    for def in &p.defs {
        match decl_of(p, def) {
            // `is_checked` first: it records a listed file as reached (`never_met`), also when
            // every function of it is one the check skips.
            Some(("c", d))
                if std_files.contains(&d.span.file)
                    && is_checked(sm, root, d.span.file, target.contains("-windows"))
                    && !NO_PUBLIC_HEADER.iter().any(|(name, _)| *name == d.name)
                    && !DIFFERS_PER_LIBC
                        .iter()
                        .any(|(name, on, _)| *name == d.name && target.contains(on)) =>
            {
                decls.push(d)
            }
            _ => {}
        }
    }
    let Some(zig_target) = zig_target(target) else {
        return;
    };
    if decls.is_empty() {
        return;
    }
    let headers: Vec<String> = std_headers(target).iter().map(|h| h.to_string()).collect();
    let read = LibraryHeaders {
        headers: &headers,
        defines: &std_defines(target),
        includes: &[],
    };
    check_library(
        root,
        "c",
        read,
        &decls,
        (zig_target, target),
        &mut vec![],
        diags,
    );
}

#[cfg(test)]
mod tests {
    use super::{CHECKED, CHECKED_POSIX};

    /// A renamed or moved file would drop out of the check without a word: each one listed is
    /// in std and declares C functions, and each list is sorted, each file once, in one list.
    #[test]
    fn every_checked_file_is_in_std_and_declares_c_functions() {
        let std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        for file in CHECKED.iter().chain(CHECKED_POSIX) {
            let text = std::fs::read_to_string(std.join(file)).unwrap_or_else(|e| {
                panic!("std/{file}, which CHECKED or CHECKED_POSIX lists: {e}")
            });
            assert!(
                text.contains("declare c(\"c\""),
                "std/{file} declares no C functions: take it out of CHECKED"
            );
        }
        let mut sorted = CHECKED.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, CHECKED, "CHECKED is sorted, each file once");
        let mut sorted = CHECKED_POSIX.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted, CHECKED_POSIX,
            "CHECKED_POSIX is sorted, each file once"
        );
        for file in CHECKED_POSIX {
            assert!(!CHECKED.contains(file), "std/{file} is in both lists");
        }
    }
}
