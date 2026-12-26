//! The source generators' hosts, which `velt` builds beside the layout directories:
//! `<root>/generate-host/<key>/` with the executable, its objects and a `lock` file. A host is built
//! for one compiler, so each new one leaves the last one's behind: they count and are collected as
//! entries are, by their time of use, which is the lock file's.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{files, form};

/// The hosts' directory in the root.
pub const HOSTS: &str = "generate-host";
/// In a host's directory: held shared while the host runs.
pub const HOST_LOCK: &str = "lock";

/// A host's directory, when it was used last, and what it takes on disk.
pub(crate) struct Host {
    pub dir: PathBuf,
    pub used: SystemTime,
    pub bytes: u64,
}

/// The hosts of the cache at `root`.
pub(crate) fn all(root: &Path) -> Vec<Host> {
    let Ok(entries) = fs::read_dir(root.join(HOSTS)) else {
        return vec![];
    };
    let dirs = (entries.flatten()).filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
    dirs.filter_map(|e| {
        let dir = e.path();
        if !form::is_host(&dir, &e.file_name().to_string_lossy()) {
            return None;
        }
        let used = used(&dir)?;
        let bytes = files::disk_bytes(&dir);
        Some(Host { dir, used, bytes })
    })
    .collect()
}

fn used(dir: &Path) -> Option<SystemTime> {
    let meta = fs::metadata(dir.join(HOST_LOCK));
    meta.and_then(|m| m.modified()).ok()
}

/// For a collection: remove the host in `dir`, unless it runs, is being built, or was used since
/// the collection looked at it.
pub(crate) fn collect(dir: &Path) {
    let lock = fs::File::options().write(true).open(dir.join(HOST_LOCK));
    if lock.as_ref().is_ok_and(|l| l.try_lock().is_err()) || used(dir).is_some_and(files::in_use) {
        return;
    }
    let _ = fs::remove_dir_all(dir);
}
