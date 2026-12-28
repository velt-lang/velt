//! macOS and Linux: a host ends when its supervisor is gone, however that ended. The supervisor stops
//! its host when it exits by itself, but not when it is killed, and a host that checks a program then
//! went on for as long as that took, and its program for good. A thread asks who the host's parent is:
//! another process takes a child over whose parent is gone. (On Windows the supervisor's job object
//! ends its programs with it: `job`.)

use std::time::Duration;

/// The supervisor's process id, in the environment of a host it starts.
pub const SUPERVISOR_ENV: &str = "VELT_DEV_SUPERVISOR";

/// How often the thread asks: with [`GRACE`] a program is gone within two seconds.
const LOOK: Duration = Duration::from_millis(200);
/// How long the program gets to end by itself, as when it is stopped for its next version
/// (`child::STOP_GRACE`), but shorter: nobody waits for what it would still say.
const GRACE: Duration = Duration::from_millis(1000);

/// In a host, before it starts a thread: ends this process once the supervisor that started it is
/// gone.
pub fn end_with_supervisor() {
    let supervisor = std::env::var(SUPERVISOR_ENV).ok();
    // Not for what the program starts: it isn't their parent.
    std::env::remove_var(SUPERVISOR_ENV);
    let Some(supervisor) = supervisor.and_then(|pid| pid.parse::<libc::pid_t>().ok()) else {
        return;
    };
    let look = move || {
        while !is_orphan(supervisor) {
            std::thread::sleep(LOOK);
        }
        end();
    };
    // Without a thread the host is as it was before there was one.
    let _ = (std::thread::Builder::new().name("velt-dev-orphan".into())).spawn(look);
}

/// Is `supervisor`, which was this process's parent, gone? Linux gives the process to `init` or to a
/// nearer reaper then. On macOS another parent may also be a debugger that is attached (`ptrace` makes
/// it one), so only the one that takes orphans over counts there.
fn is_orphan(supervisor: libc::pid_t) -> bool {
    // SAFETY: a plain system call, which can't fail.
    let parent = unsafe { libc::getppid() };
    match cfg!(target_vendor = "apple") {
        true => parent == 1,
        false => parent != supervisor,
    }
}

/// Ends this process the way a supervisor stops it: asked first (a host that still checks has
/// nothing that answers, and ends at once), then killed.
fn end() -> ! {
    // SAFETY: plain system calls on this process.
    unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
    std::thread::sleep(GRACE);
    // SAFETY: as above; nothing of the process runs after it.
    unsafe {
        libc::kill(libc::getpid(), libc::SIGKILL);
        libc::_exit(128 + libc::SIGKILL)
    }
}
