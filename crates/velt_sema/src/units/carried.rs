//! The units with packages in them that a toolchain carries: beside its std's unit (`lib/std-unit`),
//! each as its difference to that one ([`super::difference`]), as the two are the same for the most
//! part. The first check of a program with such packages puts theirs together in the directory of
//! units, and that check and the ones after it start from it as from one made here.
//!
//! What a program needs is found by name: std's key and the packages' ([`super::disk::path`]). So a
//! program without them looks for nothing, and neither does one with another version of them. A
//! difference that is damaged, or of another std's unit, is as none at all, and the unit is made.

use std::path::{Path, PathBuf};

use super::at::units_say;
use super::{at, difference, disk, made};
use crate::CheckOptions;

/// The extension of a carried unit's file, whose name is the unit's.
const EXTENSION: &str = "difference";

/// Have the unit at `path`, one with packages in it of a check with `opts` and `voids`
/// ([`disk::path`]), from the toolchain's, where it isn't there and the toolchain carries it.
pub(crate) fn bring(path: &Path, opts: CheckOptions, voids: bool) {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let (Some((_, packages)), Some(std_key)) = (name.split_once('-'), opts.std_key) else {
        return;
    };
    let Some(dir) = at::toolchain_dir(std_key).filter(|_| !path.exists()) else {
        return;
    };
    let named = |voids, rest: String| {
        let key = disk::key(std_key, opts, voids);
        std::fs::read(dir.join(format!("{key:016x}{rest}")))
    };
    let Ok(carried) = named(voids, format!("-{packages}.{EXTENSION}")) else {
        return;
    };
    let started = std::time::Instant::now();
    let base = named(false, ".unit".into()).unwrap_or_default();
    let unit = difference::apply(&base, &carried);
    let how = match unit.map(|unit| disk::write(path, &unit)) {
        Some(true) => "put together",
        Some(false) => "not put together: it can't be written",
        None => "not put together: it is damaged",
    };
    units_say(format_args!(
        "the toolchain's unit with the packages {how} ({:.1} ms)",
        started.elapsed().as_secs_f64() * 1e3
    ));
}

/// Of the units in `dir`, a toolchain's being packaged, leave each with packages in it as its
/// difference to std's: how many there are.
pub fn units_as_differences(dir: &Path) -> std::io::Result<usize> {
    let units: Vec<PathBuf> = (std::fs::read_dir(dir)?.flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "unit"))
        .collect();
    let (packages, std): (Vec<&PathBuf>, Vec<&PathBuf>) =
        units.iter().partition(|p| made::is_with_packages(p));
    let [std] = std[..] else {
        return Err(std::io::Error::other("not one unit of std alone"));
    };
    let base = std::fs::read(std)?;
    for path in &packages {
        let unit = std::fs::read(path)?;
        let carried = difference::make(&base, &unit);
        if difference::apply(&base, &carried).as_ref() != Some(&unit) {
            return Err(std::io::Error::other(
                "a unit doesn't come out of its difference",
            ));
        }
        std::fs::write(path.with_extension(EXTENSION), carried)?;
        std::fs::remove_file(path)?;
    }
    Ok(packages.len())
}
