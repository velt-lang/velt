//! What tells that a file is as it was without reading it ([`of`]), for what is kept beside a digest
//! of its contents: large files that every build asks for (a C library's sources and headers) are
//! read again only when this changed.

use std::fs::Metadata;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// `file`'s size and time of modification and, where the system has them, its number and the time of
/// its last change of any kind, which a tool that sets the first time back (an unpacked archive,
/// `touch -r`) can't set. `None` for one that isn't there, and for one changed just now: two writes
/// within a tick of the file system's clock leave the same time ([`crate::probe::is_settled`]).
///
/// On Windows std gives no time of the last change of any kind, so a tool that writes other text of
/// the same length and sets the time back goes unseen there, as with a fetched tree's stamp
/// (`tree_stamp.rs`) and a build's.
pub fn of(file: &Path) -> Option<String> {
    let meta = std::fs::metadata(file).ok()?;
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let time = time.as_nanos();
    crate::probe::is_settled(time).then(|| format!("{} {time} {}", meta.len(), more(&meta)))
}

#[cfg(unix)]
fn more(meta: &Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!("{} {}.{}", meta.ino(), meta.ctime(), meta.ctime_nsec())
}

#[cfg(not(unix))]
fn more(_: &Metadata) -> String {
    "-".into()
}
