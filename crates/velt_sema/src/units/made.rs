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
static ONLY_PACKAGES: AtomicBool = AtomicBool::new(false);
static REFUSED: Mutex<Option<Refused>> = Mutex::new(None);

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

/// The unit with a program's packages that a maker's check is to make, by its name ([`MissedUnit::name`]).
static MAKES: Mutex<Option<String>> = Mutex::new(None);

/// A check that makes units is to have the one at `path`, with the program's packages as it read them. The first
/// such check of the process says so.
pub(crate) fn makes_packages(path: &Path) {
    let mut makes = MAKES.lock().unwrap_or_else(|e| e.into_inner());
    makes.get_or_insert_with(|| MissedUnit::at(path).name());
}

/// Did this process go for another unit with packages than the one named `name`: has the program other packages, or
/// others' contents, than when that was asked for? `false` too where its check didn't get that far.
pub fn makes_another(name: &str) -> bool {
    let makes = MAKES.lock().unwrap_or_else(|e| e.into_inner());
    makes.as_ref().is_some_and(|m| m != name)
}

/// Is the unit at `path` one with packages in it (`super::disk::path`)?
pub(super) fn is_with_packages(path: &Path) -> bool {
    let name = path.file_stem().unwrap_or_default();
    name.to_string_lossy().contains('-')
}

/// The check has no unit at `path`, or none that loads.
pub(crate) fn miss(path: &Path) {
    if is_with_packages(path) {
        return miss_packages(path);
    }
    *MISSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(MissedUnit::at(path));
}

/// The check goes without the unit with the program's packages in it: there is none at `path`, or
/// none that loads.
pub(crate) fn miss_packages(path: &Path) {
    let mut missed = MISSED_PACKAGES.lock().unwrap_or_else(|e| e.into_inner());
    *missed = Some(MissedUnit::at(path));
}

/// Where it is noted that a part of the packages in the unit doesn't do for a program whose unit with all of
/// them is `all`: beside the marks of units, which go after a day (veltc `units_dir`). It is of the packages, not
/// the program: another program with the same ones, which may have no such reason, goes without a part
/// too until then or until the unit is made, and is only slower for it.
fn part_note(all: &Path) -> PathBuf {
    all.with_extension("part.mark")
}

/// A check with a part of the packages in its unit is to be made again ([`super::at::check_again`]): the
/// next one of such a program doesn't try.
pub(super) fn refuse_part() {
    let missed = MISSED_PACKAGES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(all) = &*missed {
        let _ = std::fs::write(part_note(&all.path), "");
    }
}

/// Was a program with these packages checked twice for a part of them ([`refuse_part`])?
pub(super) fn part_refused(all: &Path) -> bool {
    part_note(all).exists()
}

/// The unit with the program's packages that the last check by units would have started from
/// ([`miss_packages`]). Clears the answer.
pub fn take_missed_packages() -> Option<MissedUnit> {
    let mut missed = MISSED_PACKAGES.lock().unwrap_or_else(|e| e.into_inner());
    missed.take()
}

/// What the program's check missed, while a generator is checked in the middle of it: the generator's
/// may miss another unit, which nobody waits for, and the program's stands again after it.
pub struct ProgramsMiss(Option<MissedUnit>);

impl ProgramsMiss {
    pub fn aside() -> ProgramsMiss {
        ProgramsMiss(take_missed_packages())
    }
}

impl Drop for ProgramsMiss {
    fn drop(&mut self) {
        *MISSED_PACKAGES.lock().unwrap_or_else(|e| e.into_inner()) = self.0.take();
    }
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
    if is_with_packages(path) {
        HAVE_PACKAGES.store(true, Ordering::SeqCst);
    }
}

/// This process makes the unit with a program's packages and no other: one of std alone isn't kept, as
/// a toolchain or the cache has it, and a check ends without the program once that unit is made or
/// refused ([`makes_only_packages`]).
pub fn make_only_with_packages() {
    ONLY_PACKAGES.store(true, Ordering::SeqCst);
}

/// Does a check of this process end before the program's own part ([`make_only_with_packages`])?
pub fn makes_only_packages() -> bool {
    ONLY_PACKAGES.load(Ordering::SeqCst)
}

/// Is a unit that a check of this process makes, with `packages` in it or not, kept on disk?
pub(crate) fn keeps(packages: bool) -> bool {
    packages || !makes_only_packages()
}

/// Why the packages of a program are in no unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// For what one of them is: no program with them has one.
    ForThem(String),
    /// For what this program is.
    ForTheProgram(String),
}

/// The packages of the program can't be in a unit.
pub(crate) fn refuse(why: Refused) {
    *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
}

/// Why the packages of the program can't be in a unit, if a check of this process found that
/// ([`refuse`]).
pub fn refused_packages() -> Option<Refused> {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).clone()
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
