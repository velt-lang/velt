//! How long `velt dev` waits before it starts a version again that ended in a panic.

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
