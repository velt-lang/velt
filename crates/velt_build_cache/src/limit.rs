//! What the cache takes, as every process sharing it knows it without looking at each file: a count
//! in `<layout>/size`, to which each process adds what it stored when it ends a build, and which a
//! collection sets to what it left. Without it each build knew only what it stored itself, so any
//! number of small ones took the cache past its limit until the next hourly collection.
//!
//! The count is a guess on the high side (entries stored again, rounded sizes), but for the partly
//! used blocks of the packs: a collection comes early rather than late.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::pack::now_minutes;

/// The count's file.
const SIZE: &str = "size";
/// Held by the process that collects.
const COLLECTING: &str = "gc.lock";

/// What the count's file says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Size {
    /// Bytes the cache takes.
    bytes: u64,
    /// Bytes the last collection left of what it found.
    left: u64,
    /// When it was, in minutes since 1970; 0 when that isn't known: a new count, or one written by
    /// a velt that kept two numbers.
    looked: u32,
}

impl Size {
    /// Whether the cache is to be collected. One that a collection could not bring under `limit` (it
    /// leaves what builds may be using) first grows by a quarter of it again: another look at once
    /// would find the same.
    pub(crate) fn is_over(self, limit: u64) -> bool {
        match self.left <= limit {
            true => self.bytes > limit,
            false => self.bytes > self.left.saturating_add(limit / 4),
        }
    }

    /// Whether a collection looked at every entry less than `ago` ago and left them under `limit`
    /// (one that could not looks again each hour).
    pub(crate) fn is_known_under(self, limit: u64, ago: Duration) -> bool {
        let since = now_minutes().saturating_sub(self.looked);
        self.left <= limit && u64::from(since) * 60 < ago.as_secs()
    }

    fn parse(text: &str) -> Option<Size> {
        let mut numbers = text.split_whitespace();
        let (bytes, left) = (numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?);
        let looked = numbers.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        Some(Size {
            bytes,
            left,
            looked,
        })
    }
}

/// Starts the count at nothing where there is none: whether this process did. For a cache that holds
/// nothing yet (`is_new`; its first builds need no look at every shard, about 2 ms of each on a CI
/// run), and before one without a count is measured: until that is done nobody has looked at its
/// entries, also when the build is killed meanwhile. `false` too where it can't be written.
pub(crate) fn start(dir: &Path, is_new: bool) -> bool {
    let mut started = false;
    let size = update(dir, |size| {
        started = size.is_none();
        size.or(Some(Size {
            looked: if is_new { now_minutes() } else { 0 },
            ..Size::default()
        }))
    });
    started && size.is_some()
}

/// Adds `grown` to the count of the layout directory `dir` and gives it. `None` when there is no
/// count (a cache of a velt that kept none) or it can't be kept.
pub(crate) fn add(dir: &Path, grown: u64) -> Option<Size> {
    update(dir, |size| {
        size.map(|size| Size {
            bytes: size.bytes.saturating_add(grown),
            ..size
        })
    })
}

/// The count, if there is one.
pub(crate) fn read(dir: &Path) -> Option<Size> {
    update(dir, |size| size)
}

/// After a collection that found the cache taking `found` bytes, and `now` at its end: the count
/// was `before` when it started, so what other processes have added since still counts.
///
/// What they stored meanwhile is in `now` too. It is not what the collection had to leave, so
/// `left` is never more than `found`: a collection that found the cache just under its limit (the
/// count is a guess on the high side) removes nothing, and a small entry stored beside it would
/// otherwise put `left` over the limit, and the cache could grow by a quarter of it unlooked at
/// ([`Size::is_over`]). One that found it over the limit takes it down to three quarters, so more
/// than the last quarter must be stored beside it for that; its count then brings the next look.
pub(crate) fn settle(dir: &Path, before: Option<Size>, found: u64, now: u64) {
    update(dir, |size| {
        let bytes = |size: Option<Size>| size.unwrap_or_default().bytes;
        let since = bytes(size).saturating_sub(bytes(before));
        Some(Size {
            bytes: now.saturating_add(since),
            left: now.min(found),
            looked: now_minutes(),
        })
    });
}

/// The count changed by `change`, under its file's lock, which is held for a read and a write.
fn update(dir: &Path, change: impl FnOnce(Option<Size>) -> Option<Size>) -> Option<Size> {
    fs::create_dir_all(dir).ok()?;
    let mut file = open(dir.join(SIZE)).ok()?;
    file.lock().ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let old = Size::parse(&text);
    let size = change(old);
    if size != old {
        let text = size.map(|s| format!("{} {} {}\n", s.bytes, s.left, s.looked));
        file.set_len(0).ok()?;
        file.seek(SeekFrom::Start(0)).ok()?;
        file.write_all(text.unwrap_or_default().as_bytes()).ok()?;
    }
    size
}

/// Waits for a collection under way in another process, and keeps others from starting one until
/// the returned file is dropped.
pub(crate) fn collecting(dir: &Path) -> std::io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let file = open(dir.join(COLLECTING))?;
    file.lock()?;
    Ok(file)
}

/// Is a count in the layout directory `dir`?
pub(crate) fn is_count(dir: &Path) -> bool {
    fs::read_to_string(dir.join(SIZE)).is_ok_and(|text| Size::parse(&text).is_some())
}

/// The files of this module in a layout directory.
pub(crate) fn is_own_file(name: &str) -> bool {
    [SIZE, COLLECTING, crate::UNKEPT].contains(&name)
}

fn open(path: PathBuf) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}
