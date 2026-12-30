//! Watched directories that were replaced by others under their names: moved away with a new copy put
//! there, or deleted and made again. The system's notifications are of a directory, wherever it is by
//! then, and nothing reports what is made under its old name, so the names are looked at again every
//! [`LOOK`], less often where that takes long.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use notify::{RecursiveMode, Watcher as _};

use super::{Notifier, Watcher};

/// How often each watched directory is looked for under its name: one call to the system for each.
pub(super) const LOOK: Duration = Duration::from_millis(250);

/// How long to wait after a look that took `took`: at most a fiftieth of the time goes to looking, also
/// where a call takes long (a network, a disk whose files are scanned).
fn rest_after(took: Duration) -> Duration {
    LOOK.max(took * 50)
}

/// Which directory one is, whatever its name. A number is given again once its directory is gone, so
/// the time it was made counts too, where the file system knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Which {
    number: (u64, u64),
    made: Option<SystemTime>,
}

impl Which {
    /// The directory `path` leads to, if there is one.
    fn at(path: &Path) -> Option<Which> {
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_dir())?;
        Some(Which {
            number: number(path, &meta)?,
            made: meta.created().ok(),
        })
    }
}

/// The disk a directory is on and its number there.
#[cfg(unix)]
fn number(_: &Path, meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(windows)]
fn number(path: &Path, _: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_READ_ATTRIBUTES,
    };
    // Its attributes alone, for which nobody's use of it is in the way; the flag opens directories.
    let mut options = std::fs::OpenOptions::new();
    options.access_mode(FILE_READ_ATTRIBUTES);
    let dir = (options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)).ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for as long as `dir` is, and the call writes the structure it is
    // given.
    let known = unsafe { GetFileInformationByHandle(dir.as_raw_handle(), &raw mut info) != 0 };
    let index = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    known.then(|| (info.dwVolumeSerialNumber.into(), index))
}

#[cfg(not(any(unix, windows)))]
fn number(_: &Path, _: &std::fs::Metadata) -> Option<(u64, u64)> {
    Some((0, 0))
}

impl Notifier {
    /// Watch exactly `dirs`, each where it is now. Whether one that was watched is another now.
    pub(super) fn watch(&mut self, dirs: &BTreeSet<PathBuf>) -> notify::Result<bool> {
        let mut replaced = false;
        for gone in self.watched.keys().filter(|d| !dirs.contains(*d)) {
            let _ = self.watcher.unwatch(gone);
        }
        self.watched.retain(|d, _| dirs.contains(d));
        self.looked = Instant::now();
        for dir in dirs {
            // Before it is watched: one that replaces it in between is another at the next look.
            let now = Which::at(dir);
            let had = self.watched.get(dir).copied().flatten();
            if now.is_some() && now == had && !self.lost.contains(dir) {
                continue;
            }
            replaced |= self.watched.contains_key(dir);
            // (Of one that is gone the watch may be, too.)
            let _ = self.watcher.unwatch(dir);
            let watching = now.map(|_| self.watcher.watch(dir, RecursiveMode::NonRecursive));
            let now = match watching {
                // It went away meanwhile.
                Some(Err(_)) if !dir.is_dir() => None,
                Some(Err(e)) => return Err(e),
                _ => now,
            };
            self.watched.insert(dir.clone(), now);
        }
        self.lost.clear();
        Ok(replaced)
    }

    /// Of these paths, which were deleted or renamed, the watched directories are to be watched anew,
    /// whatever has their names now.
    pub(super) fn lost<'a>(&mut self, gone: impl Iterator<Item = &'a PathBuf>) {
        let watched = &self.watched;
        self.lost
            .extend(gone.filter(|p| watched.contains_key(*p)).cloned());
    }

    /// The directories whose names lead to others than those watched, looked at every [`LOOK`].
    fn replaced(&mut self) -> Vec<PathBuf> {
        if self.looked.elapsed() < self.rest {
            return vec![];
        }
        let start = Instant::now();
        let replaced = (self.watched.iter())
            .filter(|(dir, which)| self.lost.contains(*dir) || Which::at(dir) != **which)
            .map(|(dir, _)| dir.clone())
            .collect();
        self.looked = Instant::now();
        self.rest = rest_after(start.elapsed());
        replaced
    }
}

impl Watcher {
    /// Watches the directories that were replaced where they are now, and looks at what is in them:
    /// whether a watched file changed with them, or a source file is new.
    pub(super) fn check_replaced(&mut self) -> bool {
        let replaced = self.notifier.as_mut().map(Notifier::replaced);
        let replaced = replaced.unwrap_or_default();
        if replaced.is_empty() {
            return false;
        }
        self.resolved = None;
        self.follow();
        // Another file with the time and the length of the one that was read is compared by its text.
        let here = |file: &Path| replaced.iter().any(|d| super::directory(file) == *d);
        let files: Vec<_> = (self.files.iter())
            .filter(|(file, _)| here(file))
            .map(|(file, stamp)| (file.clone(), *stamp))
            .collect();
        let mut changed = false;
        for (file, old) in files {
            changed |= self.look(&file, old, true);
        }
        // (What links lead to, and new source files.)
        changed | self.check_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_looks_are_far_apart() {
        assert_eq!(rest_after(Duration::from_micros(300)), LOOK);
        assert_eq!(
            rest_after(Duration::from_millis(300)),
            Duration::from_secs(15)
        );
    }
}
