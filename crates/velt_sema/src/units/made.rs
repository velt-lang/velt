//! What the last check by units found of its unit on disk, for the driver, which has a unit that is
//! missing made for the checks after it (veltc `driver::units_background`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

static MISSED: Mutex<Option<MissedUnit>> = Mutex::new(None);
static MISSED_PACKAGES: Mutex<Option<MissedUnit>> = Mutex::new(None);
static HAVE: AtomicBool = AtomicBool::new(false);
static HAVE_PACKAGES: AtomicBool = AtomicBool::new(false);

/// The file of a unit that a check found missing, or that didn't load.
pub struct MissedUnit {
    path: PathBuf,
    /// When it was written; `None`: it wasn't there.
    written: Option<SystemTime>,
}

fn written(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl MissedUnit {
    fn at(path: &Path) -> MissedUnit {
        MissedUnit {
            path: path.to_path_buf(),
            written: written(path),
        }
    }

    /// Was the unit written since?
    pub fn is_written(&self) -> bool {
        written(&self.path).is_some_and(|now| self.written != Some(now))
    }

    /// The name of its file without the extension: of the unit's key.
    pub fn name(&self) -> String {
        let name = self.path.file_stem().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

/// The check has no unit at `path`, or none that loads.
pub(crate) fn miss(path: &Path) {
    *MISSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(MissedUnit::at(path));
}

/// The check goes over std's unit alone: there is none at `path`, with the program's packages in it.
pub(crate) fn miss_packages(path: &Path) {
    let mut missed = MISSED_PACKAGES.lock().unwrap_or_else(|e| e.into_inner());
    *missed = Some(MissedUnit::at(path));
}

/// The unit with the program's packages that the last check by units would have started from
/// ([`miss_packages`]). Clears the answer.
pub fn take_missed_packages() -> Option<MissedUnit> {
    let mut missed = MISSED_PACKAGES.lock().unwrap_or_else(|e| e.into_inner());
    missed.take()
}

/// The unit for want of which the last check by units was refused (`super::take_stubs_refused`), if
/// that was why. Clears the answer. A unit that loads and isn't for the program is there: making it
/// again gives one that is refused again.
pub fn take_missed() -> Option<MissedUnit> {
    MISSED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// The check has its unit on disk, at `path`, with packages in it where its name says so (`super::disk::path`).
pub(crate) fn have_at(path: &Path) {
    have(true);
    let name = path.file_stem().unwrap_or_default();
    if name.to_string_lossy().contains('-') {
        HAVE_PACKAGES.store(true, Ordering::SeqCst);
    }
}

/// Did a check of this process read or write a unit with packages in it?
pub fn have_packages_unit() -> bool {
    HAVE_PACKAGES.load(Ordering::SeqCst)
}

/// The check has its unit on disk, with its facts: it loaded it or wrote it.
pub(crate) fn have(on_disk: bool) {
    HAVE.store(on_disk, Ordering::SeqCst);
}

/// Did the last check by units load or write the unit of its own std? Another one in the same
/// directory, however new, says nothing of it.
pub fn have_unit() -> bool {
    HAVE.load(Ordering::SeqCst)
}
