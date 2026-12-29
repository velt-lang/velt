//! What `velt dev` does with a version that ended by itself: how long it waits before it starts one again
//! that ended in a panic, and what it says of one that crashed.

/// A version that ran at least this long before it panicked starts again at once, and the count
/// of quick panics starts over; one that panicked sooner (as it starts, or a second or so after,
/// perhaps every time) waits [`restart_delay`] first, longer each time.
pub(super) const STABLE_RUN: std::time::Duration = std::time::Duration::from_secs(10);

/// The longest a restart after quick panics waits.
pub(super) const MAX_RESTART_DELAY: std::time::Duration = std::time::Duration::from_secs(30);

/// How long to wait before restarting after `quick` quick panics in a row (the last included):
/// 1 s, 2 s, 4 s … up to [`MAX_RESTART_DELAY`]; none after a version that ran a while (0).
/// After a version that ran `ran` (unknown: as short as can be) ended with [`PANIC_EXIT`],
/// following `quick` quick panics in a row: the count from now on, and how long to wait before
/// starting it again.
pub(super) fn after_panic(
    ran: Option<std::time::Duration>,
    quick: u32,
) -> (u32, std::time::Duration) {
    if ran.is_some_and(|ran| ran >= STABLE_RUN) {
        return (0, std::time::Duration::ZERO);
    }
    let quick = quick.saturating_add(1);
    (quick, restart_delay(quick))
}

pub(super) fn restart_delay(quick: u32) -> std::time::Duration {
    if quick == 0 {
        return std::time::Duration::ZERO;
    }
    let doubled = 1u64.checked_shl(quick - 1).unwrap_or(u64::MAX);
    std::time::Duration::from_secs(doubled).min(MAX_RESTART_DELAY)
}

/// What `velt dev` says when the running host ended (`status`) or stopped answering (`None`)
/// during a reload.
pub(super) fn lost_host_message(status: Option<std::process::ExitStatus>) -> String {
    let Some(status) = status else {
        return "the running program stopped answering during the reload".into();
    };
    match crash(status) {
        Some(how) => format!("the running program crashed during the reload ({how})"),
        None => format!(
            "the running program exited during the reload (exit code {})",
            crate::commands::exit_code(status)
        ),
    }
}

/// How a process that crashed ended (a fatal signal, or a Windows exception code); `None` for
/// an exit.
pub(super) fn crash(status: std::process::ExitStatus) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Some(format!("signal {signal}"));
        }
    }
    // NTSTATUS error codes (0xC...): an unhandled exception or a fail-fast ended the process.
    #[cfg(windows)]
    if let Some(code) = status.code().map(|c| c as u32).filter(|c| c >> 30 == 3) {
        return Some(format!("exit code {code:#x}"));
    }
    let _ = status;
    None
}
