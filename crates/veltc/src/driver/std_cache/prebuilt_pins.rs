//! Pins of cached prebuilt objects (`prebuilt.rs` "Pinned"): a build's own hard link or copy of an
//! object it links, in a temporary directory removed with the pin, and the sweep of the ones killed
//! builds left.

use std::path::{Path, PathBuf};

/// A temporary directory of a build's own holding a pinned object ([`pin`]), removed when it is
/// dropped.
#[derive(Debug)]
pub(crate) struct Pinned(PathBuf);

impl Drop for Pinned {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The cached object `cached` taken out of the cache's reach for this build: a hard link to it
/// (a copy where the file system has none) in a temporary directory of the build's own, removed
/// with the directory. `None` when it is gone already. The first pin of a process sweeps the
/// stale pin directories when the marker `swept` says that is due ([`sweep_due`]).
pub(super) fn pin(cached: &Path, swept: &Path) -> Option<(Pinned, PathBuf)> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static SWEPT: std::sync::Once = std::sync::Once::new();
    let temp = std::env::temp_dir();
    SWEPT.call_once(|| {
        let now = std::time::SystemTime::now();
        if sweep_due(swept, now) {
            sweep_stale_pins(&temp, now);
        }
    });
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = temp.join(format!("{PIN_PREFIX}{}-{n}", std::process::id()));
    // A new directory only this user can write to: one that is there already (left by a killed
    // process of the same id, or made by someone else) is a miss.
    #[cfg(unix)]
    let created =
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&dir);
    #[cfg(not(unix))]
    let created = std::fs::DirBuilder::new().create(&dir);
    created.ok()?;
    let dir = Pinned(dir);
    let to = dir.0.join("object");
    let placed = std::fs::hard_link(cached, &to).or_else(|_| std::fs::copy(cached, &to).map(drop));
    placed.ok().map(|()| (dir, to))
}

/// What the name of every pin directory ([`pin`]) starts with: `velt-hook-<pid>-<n>`.
const PIN_PREFIX: &str = "velt-hook-";

/// How old a pin directory has to be to be taken as left by a build that was killed: older than
/// any build runs.
const STALE_PIN: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// The marker beside the manifests whose time is the last sweep of stale pin directories.
pub(super) const SWEPT: &str = "swept";

/// How often the stale pin directories are swept: listing the temporary directory, which can
/// hold thousands of entries, costs a build more than the rest of its prebuilt lookups.
pub(super) const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Is a sweep due at `now`: the marker `swept` is missing or older than [`SWEEP_EVERY`]? A due
/// sweep renews the marker first (a marker that cannot be written sweeps at every build, as
/// before the marker).
pub(super) fn sweep_due(swept: &Path, now: std::time::SystemTime) -> bool {
    let at = std::fs::metadata(swept).and_then(|m| m.modified());
    if at.is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age < SWEEP_EVERY)) {
        return false;
    }
    if let Some(dir) = swept.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::File::create(swept).and_then(|f| f.set_modified(now));
    true
}

/// Remove the pin directories in `temp` last changed more than [`STALE_PIN`] before `now`: a build
/// killed between its check and its end (`kill -9`, Ctrl-C) leaves its own, holding a hard link
/// to an object (which keeps the cache's file alive) or a copy of one. Once per process, at its
/// first pin. A directory it can't remove (another user's) stays.
pub(super) fn sweep_stale_pins(temp: &Path, now: std::time::SystemTime) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        if !name.as_encoded_bytes().starts_with(PIN_PREFIX.as_bytes()) {
            continue;
        }
        let changed = e.metadata().and_then(|m| m.modified());
        let stale = changed.is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > STALE_PIN));
        if stale && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}
