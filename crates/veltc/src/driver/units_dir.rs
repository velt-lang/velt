//! The build cache's directory of std's units (`all_std::units_dir`, velt_sema `units::disk`): what
//! stays in it. Each compiler, target and edit of std makes a unit of std, and each set of
//! packages one of std with them (`VELT_UNITS_PACKAGES`), of about 25 MB; nothing else removes
//! them.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How many units stay, the last used ones: std's newest, and this many others, as far as
/// [`UNITS_SIZE`] goes. A check that takes a unit from disk makes it the last used one.
const OTHERS_KEPT: usize = 6;

/// The size of all units that stay, in bytes.
const UNITS_SIZE: u64 = 200 << 20;

/// What is this young stays: a check may be about to read it, or a warm-up to write it.
const YOUNG: Duration = Duration::from_secs(60);

/// What is this old was left behind: whoever wrote it is gone.
const LEFT_BEHIND: Duration = Duration::from_secs(60 * 60);

/// Is `dir` the build cache's own directory of units, not one `VELT_UNITS_DISK` names?
pub(crate) fn is_own(dir: &Path) -> bool {
    crate::build_cache::root().is_some_and(|root| {
        dir == crate::build_cache::with_limit(&root, u64::MAX).own_dir("std-unit")
    })
}

struct Unit {
    path: PathBuf,
    used: SystemTime,
    size: u64,
}

/// Remove from the units' directory `dir` all units but the ones that stay, the facts and marks
/// of units long gone, and what makers that were killed left there.
pub(crate) fn keep_newest(dir: &Path) {
    keep_newest_within(dir, UNITS_SIZE);
}

fn keep_newest_within(dir: &Path, size: u64) {
    let units = files_of(dir, "unit");
    let old_units = gone(&units, size);
    // The facts of a unit don't name it: with one of std's gone, those of others go too, so that no
    // build looks for a unit that isn't there. A unit that is there still gets its facts again
    // when it is made again, which only reads it.
    let std_gone = old_units.iter().any(|p| of_std(p));
    for old in old_units {
        // A check that reads it now has it open, or has read it: on Windows too, a file opened
        // as Rust opens it may be removed under its reader, who keeps what he opened.
        let _ = std::fs::remove_file(old);
    }
    for old in files_of(dir, "facts").into_iter().skip(match std_gone {
        true => 1,
        false => 1 + OTHERS_KEPT,
    }) {
        let _ = std::fs::remove_file(old.path);
    }
    remove_left_behind(dir);
}

/// The files of `dir` with this extension, the last used first.
fn files_of(dir: &Path, extension: &str) -> Vec<Unit> {
    let mut files: Vec<Unit> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == extension))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some(Unit {
                path: e.path(),
                used: meta.modified().ok()?,
                size: meta.len(),
            })
        })
        .collect();
    files.sort_by(|a, b| (b.used, &b.path).cmp(&(a.used, &a.path)));
    files
}

/// Is `unit` of std alone? One with packages has their key after std's (`units::disk::path`).
fn of_std(unit: &Path) -> bool {
    let name = unit.file_stem().unwrap_or_default();
    !name.to_string_lossy().contains('-')
}

/// Which of `units`, the last used first, don't stay.
fn gone(units: &[Unit], size: u64) -> Vec<&Path> {
    let std = units.iter().position(|u| of_std(&u.path));
    let mut left = size.saturating_sub(std.map_or(0, |i| units[i].size));
    let (mut others, mut gone) = (0, vec![]);
    for (i, u) in units.iter().enumerate() {
        if Some(i) == std || u.used.elapsed().is_ok_and(|a| a < YOUNG) {
            continue;
        }
        if others < OTHERS_KEPT && u.size <= left {
            (others, left) = (others + 1, left - u.size);
            continue;
        }
        // One that doesn't fit leaves no room for the ones used before it.
        (others, left) = (OTHERS_KEPT, 0);
        gone.push(u.path.as_path());
    }
    gone
}

/// Remove what makers that were killed left in the units' directory: a warm-up's program
/// (`commands::warm`), a file being written, and marks that nobody met for long
/// (`units_background`). What one at work writes is younger.
fn remove_left_behind(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let program = e.file_name().to_string_lossy().starts_with("warm-");
        let after = match path.extension() {
            _ if program => LEFT_BEHIND,
            Some(x) if x == "tmp" => LEFT_BEHIND,
            // Of a part of the packages (velt_sema `units::made`).
            Some(x) if x == "mark" && e.file_name().to_string_lossy().ends_with(".part.mark") => {
                super::units_background::REFUSED_FOR
            }
            Some(x) if x == "mark" => super::units_background::KEPT_FOR,
            _ => continue,
        };
        let age = (e.metadata().ok())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok());
        if age.is_some_and(|a| a > after) {
            let _ = match program {
                true => std::fs::remove_dir_all(&path),
                false => std::fs::remove_file(&path),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of `size` bytes last used `minutes` ago.
    fn file(dir: &Path, name: &str, size: u64, minutes: u64) {
        let file = std::fs::File::create(dir.join(name)).unwrap();
        file.set_len(size).unwrap();
        let used = SystemTime::now() - Duration::from_secs(minutes * 60);
        file.set_modified(used).unwrap();
    }

    fn left(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = (std::fs::read_dir(dir).unwrap())
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn std_s_newest_and_the_last_used_others_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        // Std's own was used before all others, and stays; std's of an older velt goes.
        file(dir, "aa.unit", 1, 100);
        file(dir, "bb.unit", 1, 200);
        for i in 0..8 {
            file(dir, &format!("aa-{i}.unit"), 1, 10 + i);
        }
        keep_newest_within(dir, 1000);
        let mut want: Vec<String> = (0..6).map(|i| format!("aa-{i}.unit")).collect();
        want.push("aa.unit".into());
        assert_eq!(left(dir), want);
    }

    #[test]
    fn no_more_than_the_size_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        file(dir, "aa.unit", 40, 100);
        file(dir, "aa-1.unit", 40, 10);
        file(dir, "aa-2.unit", 40, 20);
        file(dir, "aa-3.unit", 10, 30);
        // Being made or read: it stays whatever its size.
        file(dir, "aa-4.unit", 500, 0);
        keep_newest_within(dir, 100);
        assert_eq!(left(dir), ["aa-1.unit", "aa-4.unit", "aa.unit"]);
    }

    #[test]
    fn what_a_killed_maker_left_goes_when_it_is_old() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        file(dir, "aa.77.tmp", 1, 61);
        file(dir, "aa.78.tmp", 1, 5);
        file(dir, "aa-1.mark", 1, 31 * 24 * 60);
        file(dir, "aa-2.mark", 1, 25 * 60);
        file(dir, "aa-2.part.mark", 1, 25 * 60);
        std::fs::create_dir(dir.join("warm-5")).unwrap();
        keep_newest_within(dir, 100);
        assert_eq!(left(dir), ["aa-2.mark", "aa.78.tmp", "warm-5"]);
    }
}
