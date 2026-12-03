//! Fetching the pinned zig's archive without holding up builds: release builds ask for it on every
//! machine without zig (#4195), and fall back to a system clang when it can't be had.
//!
//! A server or proxy that accepts the connection and never answers would cost each build the
//! default limits (a minute of silence), so the archive is fetched with short ones for connecting
//! and for silence, and the whole limit for a download that makes progress. A failure is kept as a
//! stamp next to the cache with its time and why ([`RETRY_AFTER`]): the builds after it fall back
//! at once, until it is that old, `velt doctor` takes it back, or a download succeeds.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Seconds a failed download is remembered: builds within them don't try again.
pub(crate) const RETRY_AFTER: u64 = 600;

/// The stamp's name in the version's cache directory.
const STAMP: &str = "download-failed";

/// The limits of the archive's requests: 5 s to connect and 10 s of silence (a stalled server or
/// a dead proxy), and the default 10 minutes in all for a download that keeps arriving.
pub(crate) fn limits(max_body: usize) -> velt_http::Limits {
    velt_http::Limits {
        connect: Duration::from_secs(5),
        idle: Duration::from_secs(10),
        max_body,
        ..velt_http::Limits::DEFAULT
    }
}

/// Seconds since 1970 (0 without a clock: a stamp then always looks fresh enough to retry).
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

/// The failure remembered in `dir` at `now`, if it is less than [`RETRY_AFTER`] old: why, and how
/// many seconds ago. A stamp from the future (a clock set back) doesn't count.
pub(crate) fn failed(dir: &Path, now: u64) -> Option<(String, u64)> {
    let text = std::fs::read_to_string(dir.join(STAMP)).ok()?;
    let (time, why) = text.split_once('\n')?;
    let age = now.checked_sub(time.trim().parse().ok()?)?;
    (age < RETRY_AFTER).then(|| (why.trim().to_string(), age))
}

/// Remember in `dir` that the download failed at `now` because of `why`. Best effort: without the
/// stamp the next build only tries again.
pub(crate) fn remember(dir: &Path, now: u64, why: &str) {
    let _ = std::fs::create_dir_all(dir);
    let why = why.lines().next().unwrap_or("").trim();
    let _ = std::fs::write(dir.join(STAMP), format!("{now}\n{why}\n"));
}

/// Take back the failure remembered in `dir`, if any, and say what it was.
pub(crate) fn forget(dir: &Path, now: u64) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(STAMP)).ok()?;
    let _ = std::fs::remove_file(dir.join(STAMP));
    let (time, why) = text.split_once('\n')?;
    let ago = time
        .trim()
        .parse::<u64>()
        .ok()
        .and_then(|t| now.checked_sub(t))
        .map_or(String::new(), |s| format!(" {} min ago", s / 60));
    Some(format!("{}{ago}", why.trim()))
}

#[cfg(test)]
#[path = "zig_download_tests.rs"]
mod tests;
