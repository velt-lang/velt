//! Where std's unit is kept on disk (`super::disk`, `super::std_facts`), and whether a check by
//! units says what it did with it.
//!
//! With `VELT_UNITS=2` that is `VELT_UNITS_DISK`, and the check says on the standard error when
//! no unit serves it. With `VELT_UNITS=auto` (`velt check` only) the driver gives the directories
//! ([`units_auto`]): the build cache's, then the toolchain's. Such a check is silent, as the
//! program's user asked for nothing (`VELT_UNITS_SAY` makes it speak).

use std::path::PathBuf;
use std::sync::OnceLock;

static AUTO: OnceLock<Vec<PathBuf>> = OnceLock::new();

/// This process checks by units where one of `dirs` keeps a unit of std that serves the check
/// (`VELT_UNITS=auto`), and as a whole program otherwise, without a word about it. The first
/// directory is the one of units made on this machine.
pub fn units_auto(dirs: Vec<PathBuf>) {
    let _ = AUTO.set(dirs);
}

/// std checked as a check of its own (its rounds and passes), then the app's rounds from a copy
/// of it: `VELT_UNITS=2` and [`units_auto`].
pub(crate) fn stage2() -> bool {
    AUTO.get().is_some() || std::env::var_os("VELT_UNITS").is_some_and(|v| v == "2")
}

/// The directories std's unit is kept in: `VELT_UNITS_DISK`, or those of [`units_auto`].
pub(crate) fn dirs() -> Vec<PathBuf> {
    match std::env::var_os("VELT_UNITS_DISK") {
        Some(dir) => vec![PathBuf::from(dir)],
        None => AUTO.get().cloned().unwrap_or_default(),
    }
}

/// Is std's unit of this process's checks by units kept on disk?
pub fn units_on_disk() -> bool {
    stage2() && !dirs().is_empty()
}

/// Is std's unit kept on disk for the key of std's sources `std_key`, as far as its facts tell?
pub fn units_kept(std_key: u64) -> bool {
    super::std_facts::path_for(std_key).is_some_and(|p| p.is_file())
}

/// Where file `name` is kept: in the first directory that has it, else where it would be written
/// (the first directory). `None` when std's unit is not kept on disk.
pub(crate) fn find(name: &str) -> Option<PathBuf> {
    let dirs = dirs();
    let kept = dirs.iter().map(|d| d.join(name)).find(|p| p.is_file());
    kept.or_else(|| Some(dirs.first()?.join(name)))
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
