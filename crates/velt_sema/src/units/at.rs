//! Where std's unit is kept on disk (`super::disk`, `super::std_facts`), and whether a check by
//! units says what it did with it.
//!
//! With `VELT_UNITS=2` that is `VELT_UNITS_DISK`, and the check says on the standard error when
//! no unit serves it. In a debug build, and with `VELT_UNITS=auto` also in a check and a release
//! build, the driver gives the directory ([`units_auto`]), the build cache's. Such a check is
//! silent, as the program's user asked for nothing (`VELT_UNITS_SAY` makes it speak).
//!
//! A toolchain carries a unit of its std in a directory of its own, which is only read: the driver
//! names it for the key it is kept under ([`units_shipped`]).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static AUTO: OnceLock<Option<PathBuf>> = OnceLock::new();

/// This process checks by units where `dir` keeps a unit of std that serves the check
/// (a debug build, `VELT_UNITS=auto`), and as a whole program otherwise, without a word about it.
pub fn units_auto(dir: Option<PathBuf>) {
    let _ = AUTO.set(dir);
}

/// The keys of std's sources (`CheckOptions::std_key`) whose unit is a toolchain's, with its
/// directory.
static SHIPPED: Mutex<Vec<(u64, PathBuf)>> = Mutex::new(Vec::new());

/// What is kept under the key `std_key` is in `dir`, a toolchain's, where nothing is written.
pub fn units_shipped(std_key: u64, dir: &Path) {
    let mut shipped = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
    if !shipped.iter().any(|(k, _)| *k == std_key) {
        shipped.push((std_key, dir.to_path_buf()));
    }
}

/// Is `path` in a toolchain's directory of units ([`units_shipped`])?
pub(crate) fn read_only(path: &Path) -> bool {
    let shipped = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
    shipped.iter().any(|(_, dir)| path.starts_with(dir))
}

/// std checked as a check of its own (its rounds and passes), then the app's rounds from a copy
/// of it: `VELT_UNITS=2` and [`units_auto`].
pub(crate) fn stage2() -> bool {
    AUTO.get().is_some() || std::env::var_os("VELT_UNITS").is_some_and(|v| v == "2")
}

/// `VELT_UNITS_PACKAGES=1`: the packages the program depends on are checked with std, in its unit,
/// before the program (#7066 part B). That unit is kept under a key of the packages' code too
/// (`disk::packages_key`), so another program with the same packages takes it.
pub(crate) fn packages() -> bool {
    stage2() && std::env::var_os("VELT_UNITS_PACKAGES").is_some_and(|v| v == "1")
}

/// Which of `modules` are of the unit checked before the program's: std's, and with [`packages`]
/// those of the packages. A package that imports a file of the program has none (the tests in a
/// package's own directory, which name its files by their paths): then std's alone.
pub(crate) fn first_unit(modules: &[crate::SourceModule]) -> Vec<bool> {
    let std = || modules.iter().map(|m| m.is_std).collect();
    if !packages() {
        return std();
    }
    let first: Vec<bool> = (modules.iter())
        .map(|m| m.is_std || m.is_dependency())
        .collect();
    let program: rustc_hash::FxHashSet<&str> = (modules.iter().zip(&first))
        .filter(|(_, first)| !**first)
        .map(|(m, _)| m.path.as_str())
        .collect();
    let apart = (modules.iter())
        .filter(|m| m.is_dependency())
        .all(|m| (m.imports.iter()).all(|(_, to)| !program.contains(to.as_str())));
    match apart {
        true => first,
        false => std(),
    }
}

/// The directory std's unit is kept in: `VELT_UNITS_DISK`, or that of [`units_auto`].
pub(crate) fn dir() -> Option<PathBuf> {
    match std::env::var_os("VELT_UNITS_DISK") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => AUTO.get().cloned().flatten(),
    }
}

/// Is std's unit of this process's checks by units kept on disk?
pub fn units_on_disk() -> bool {
    stage2() && dir().is_some()
}

/// Where file `name`, of what is kept under `std_key`, is; `None` when std's unit is not kept on
/// disk.
pub(crate) fn path(std_key: u64, name: &str) -> Option<PathBuf> {
    let shipped = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
    let of_key = shipped.iter().find(|(k, _)| *k == std_key);
    match of_key {
        Some((_, dir)) => Some(dir.join(name)),
        None => Some(dir()?.join(name)),
    }
}

/// Does a check by units say nothing about them?
pub(crate) fn quiet() -> bool {
    AUTO.get().is_some() && std::env::var_os("VELT_UNITS_SAY").is_none()
}

/// Say `text` on the standard error, unless the check is [`quiet`].
pub fn units_say(text: std::fmt::Arguments) {
    if !quiet() {
        eprintln!("velt-units: {text}");
    }
}
