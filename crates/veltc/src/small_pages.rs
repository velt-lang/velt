//! The start of `velt build`, `run` and `check` without large memory pages. mimalloc asks Linux for pages of
//! 2 MB, and the system clears one at a thread's first block, 0.1 ms and more of a command that takes six
//! where nothing changed and starts eight threads, the first before `main` ([`start`]). A compile fills such pages and is faster with them, so
//! they come back as soon as it is known that there is something to do ([`end`]), before any other program is
//! started, which would inherit the setting.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// The commands that often find nothing to do.
const COMMANDS: [&str; 3] = ["build", "run", "check"];

/// From here on no large pages. The executable has the system call it before the allocator's own start, so
/// it allocates nothing.
pub extern "C" fn start() {
    if disable(true) {
        ON.store(true, Ordering::Relaxed);
    }
}

/// The command is `name`: one that always has something to do gets its large pages at once.
pub fn of_command(name: Option<&std::ffi::OsStr>) {
    if !name.is_some_and(|name| COMMANDS.iter().any(|c| name == *c)) {
        end();
    }
}

/// Large pages again. Does nothing the second time, or where the process was started without them.
pub(crate) fn end() {
    if ON.swap(false, Ordering::Relaxed) {
        disable(false);
    }
}

/// Whether that changed anything.
#[cfg(target_os = "linux")]
fn disable(yes: bool) -> bool {
    let call = |option: libc::c_int, value: libc::c_ulong| {
        const NONE: libc::c_ulong = 0;
        // SAFETY: both options take plain numbers, and only say how the kernel backs this process's memory.
        unsafe { libc::prctl(option, value, NONE, NONE, NONE) }
    };
    let now = call(libc::PR_GET_THP_DISABLE, 0);
    now >= 0 && (now != 0) != yes && call(libc::PR_SET_THP_DISABLE, yes.into()) == 0
}

#[cfg(not(target_os = "linux"))]
fn disable(_: bool) -> bool {
    false
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// (One test: the setting is the process's.)
    #[test]
    fn large_pages_are_back_at_the_end_and_for_other_commands_at_once() {
        // SAFETY: as in `disable`.
        let gone = || unsafe { libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0) } == 1;
        if gone() {
            return;
        }
        for other in [Some("fmt".as_ref()), None] {
            start();
            assert!(gone());
            of_command(other);
            assert!(!gone());
        }
        start();
        of_command(Some("build".as_ref()));
        assert!(gone());
        end();
        assert!(!gone());
        // A process that was started without them stays so.
        assert!(disable(true));
        start();
        of_command(Some("fmt".as_ref()));
        end();
        assert!(gone());
        assert!(disable(false));
    }
}
