//! What the cache takes, as every process sharing it knows it without looking at each file: a count
//! in `<layout>/size`, to which each process adds what it stored when it ends a build, and which a
//! collection sets to what it found. Without it each build knew only what it stored itself, so any
//! number of small ones took the cache past its limit until the next hourly collection.
//!
//! The count is a guess on the high side (entries stored again, rounded sizes), but for the partly
//! used blocks of the packs: a collection comes early rather than late.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The count's file.
const SIZE: &str = "size";
/// Held by the process that collects.
const COLLECTING: &str = "gc.lock";

/// Starts the count of a cache that holds nothing yet, unless another process has: its first builds
/// need no look at every shard (about 2 ms of each, on a CI run).
pub(crate) fn start(dir: &Path) {
    update(dir, |count| count.or(Some(0)));
}

/// Adds `grown` to the count of the layout directory `dir` and gives it. `None` when the count isn't
/// known (a cache of a velt that kept none) or can't be kept.
pub(crate) fn add(dir: &Path, grown: u64) -> Option<u64> {
    update(dir, |count| count.map(|count| count.saturating_add(grown)))
}

/// The count, if it is known.
pub(crate) fn count(dir: &Path) -> Option<u64> {
    update(dir, |count| count)
}

/// After a collection that found `after` bytes: the count was `before` when it started, so what
/// other processes have added since still counts.
pub(crate) fn settle(dir: &Path, before: Option<u64>, after: u64) {
    update(dir, |count| {
        let since = count.unwrap_or(0).saturating_sub(before.unwrap_or(0));
        Some(after.saturating_add(since))
    });
}

/// The count changed by `change`, under its file's lock, which is held for a read and a write.
fn update(dir: &Path, change: impl FnOnce(Option<u64>) -> Option<u64>) -> Option<u64> {
    fs::create_dir_all(dir).ok()?;
    let mut file = open(dir.join(SIZE)).ok()?;
    file.lock().ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let old = text.trim().parse().ok();
    let count = change(old);
    if count != old {
        let text = count.map(|c| c.to_string()).unwrap_or_default();
        file.set_len(0).ok()?;
        file.seek(SeekFrom::Start(0)).ok()?;
        file.write_all(text.as_bytes()).ok()?;
    }
    count
}

/// Waits for a collection under way in another process, and keeps others from starting one until
/// the returned file is dropped.
pub(crate) fn collecting(dir: &Path) -> std::io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let file = open(dir.join(COLLECTING))?;
    file.lock()?;
    Ok(file)
}

fn open(path: PathBuf) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}
