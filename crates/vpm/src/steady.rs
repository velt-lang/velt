//! What a build asks the file system again and again, asked once: while [`while_files_stay`] runs
//! a build's pipeline, the directories its files are in are taken to stay as they are, as the
//! loader takes the files it lists (`velt_loader::case::DirNames`). Every import and every module
//! asks which package its file is of, and std's snapshot asks for each file's time from several
//! places; on Windows each such question costs tens of microseconds, and a program of a few
//! hundred modules asks some ten thousand.
//!
//! Outside it (the editor, whose package graph lives on while the user works) every question
//! reads the disk. Per thread, as [`crate::probe`]'s notes are.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::probe::{self, Kind};

/// Size and modification time (`crate::probe::stat`).
type Stat = Option<(u64, u128)>;

#[derive(Default)]
struct Known {
    /// Directories by their absolute path: the canonical one (`None`: there is none).
    dirs: HashMap<PathBuf, Option<PathBuf>>,
    /// Whether the directory (the second) below a package's root (the first) is past that
    /// package's boundary (`crate::graph`).
    past: HashMap<(PathBuf, PathBuf), bool>,
    stats: HashMap<OsString, (u64, u128)>,
    /// Import candidates asked for that were no file: to compare with ([`asked`]), never an answer, as
    /// one can be made during a build.
    missed: HashSet<OsString>,
}

thread_local! {
    static KNOWN: RefCell<Option<Known>> = const { RefCell::new(None) };
}

/// Runs `f`, a build's pipeline, taking the directories to stay as they are meanwhile (module
/// docs). Nested in another, it is part of that one.
pub fn while_files_stay<T>(f: impl FnOnce() -> T) -> T {
    /// Forgets at the end, also when `f` panics (the thread may go on).
    struct Forget(bool);
    impl Drop for Forget {
        fn drop(&mut self) {
            if self.0 {
                KNOWN.with(|k| k.replace(None));
            }
        }
    }
    let first = KNOWN.with(|k| {
        let mut k = k.borrow_mut();
        let first = k.is_none();
        k.get_or_insert_with(Known::default);
        first
    });
    let _forget = Forget(first);
    f()
}

/// `ask()`, or its earlier answer: `map` of what is known, by `key`.
fn once<K: std::hash::Hash + Eq, V: Clone>(
    map: fn(&mut Known) -> &mut HashMap<K, V>,
    key: impl FnOnce() -> K,
    ask: impl FnOnce() -> V,
) -> V {
    if KNOWN.with(|k| k.borrow().is_none()) {
        return ask();
    }
    let key = key();
    let known = KNOWN.with(|k| {
        k.borrow_mut()
            .as_mut()
            .and_then(|k| map(k).get(&key).cloned())
    });
    known.unwrap_or_else(|| {
        let v = ask();
        KNOWN.with(|k| {
            if let Some(k) = k.borrow_mut().as_mut() {
                map(k).insert(key, v.clone());
            }
        });
        v
    })
}

/// `std::fs::canonicalize` of `file` (an absolute path). While files stay, a file that is no link
/// is its directory's canonical path with its name as spelled, at the cost of one `lstat`.
pub(crate) fn canonicalize(file: &Path) -> std::io::Result<PathBuf> {
    let known = KNOWN.with(|k| k.borrow().is_some());
    if let (true, Some(dir), Some(name)) = (known, file.parent(), file.file_name()) {
        let plain = std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file());
        if plain {
            let ask = || std::fs::canonicalize(dir).ok();
            if let Some(dir) = once(|k| &mut k.dirs, || dir.to_path_buf(), ask) {
                return Ok(dir.join(name));
            }
        }
    }
    std::fs::canonicalize(file)
}

/// `ask()`: is directory `dir` past the boundary of the package at `root`?
pub(crate) fn past_boundary(root: &Path, dir: &Path, ask: impl FnOnce() -> bool) -> bool {
    once(
        |k| &mut k.past,
        || (root.to_path_buf(), dir.to_path_buf()),
        ask,
    )
}

/// Resolution asks whether an import is a file, then the snapshot asks for its size and
/// time. One lookup answers both. Keep only successful file lookups: a missing candidate
/// can be created during a build.
fn lookup(path: &Path) -> (Kind, Stat) {
    KNOWN.with(|k| {
        let mut known = k.borrow_mut();
        let key = path.as_os_str();
        if let Some(&stat) = known.as_ref().and_then(|k| k.stats.get(key)) {
            return (Kind::File, Some(stat));
        }
        #[cfg(test)]
        LOOKUPS.with(|n| n.set(n.get() + 1));
        let meta = std::fs::metadata(path).ok();
        let kind = Kind::of_metadata(meta.as_ref());
        let stat = meta.as_ref().and_then(probe::stat_of);
        if let (Kind::File, Some(stat), Some(k)) = (kind, stat, known.as_mut()) {
            k.stats.insert(key.to_owned(), stat);
        } else if let Some(k) = known.as_mut() {
            k.missed.insert(key.to_owned());
        }
        (kind, stat)
    })
}

/// [`probe::is_file`] for the loader's import candidates. Even a hit must be noted
/// in the current recording for the build stamp.
pub fn is_file(path: &Path) -> bool {
    if !path.as_os_str().as_encoded_bytes().ends_with(b".velt") {
        return probe::is_file(path);
    }
    let (kind, _) = lookup(path);
    probe::note_kind(path, kind);
    kind == Kind::File
}

/// [`probe::stat`] of `path`, as it was when first asked for.
pub fn stat(path: &Path) -> Stat {
    lookup(path).1
}

/// A file's size and time if already asked for. For the first listing of std only:
/// a check for changes since a listing must ask the file system again.
pub fn known_stat(path: &Path) -> Stat {
    KNOWN.with(|k| k.borrow().as_ref()?.stats.get(path.as_os_str()).copied())
}

/// What was asked for so far: `f` is given the files found, each with its size and time ([`known_stat`]),
/// and the candidates that were none. `None` outside [`while_files_stay`], where nothing is kept.
pub fn asked<T>(
    f: impl FnOnce(&HashMap<OsString, (u64, u128)>, &HashSet<OsString>) -> T,
) -> Option<T> {
    KNOWN.with(|k| {
        let known = k.borrow();
        let known = known.as_ref()?;
        Some(f(&known.stats, &known.missed))
    })
}

#[cfg(test)]
thread_local! {
    static LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolving_and_reading_a_file_take_one_lookup_per_build() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.velt");
        LOOKUPS.with(|n| n.set(0));
        for text in ["a", "ab"] {
            std::fs::write(&file, text).unwrap();
            while_files_stay(|| {
                assert!(is_file(&file));
                assert!(known_stat(&file).is_some());
                let (_, seen) = probe::record(|| assert!(is_file(&file)));
                assert_eq!(
                    seen.probed.values().copied().collect::<Vec<_>>(),
                    [Kind::File]
                );
                assert_eq!(stat(&file).unwrap().0, text.len() as u64);
                assert_eq!(known_stat(&file), probe::stat(&file));
            });
            assert!(known_stat(&file).is_none());
        }
        assert_eq!(LOOKUPS.with(|n| n.get()), 2);
    }

    #[test]
    fn a_file_s_time_is_asked_once_while_files_stay_and_each_time_outside() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.velt");
        std::fs::write(&file, "a").unwrap();
        while_files_stay(|| {
            assert_eq!(stat(&file).unwrap().0, 1);
            while_files_stay(|| std::fs::write(&file, "ab").unwrap());
            assert_eq!(stat(&file).unwrap().0, 1);
        });
        assert_eq!(stat(&file).unwrap().0, 2);
        while_files_stay(|| assert_eq!(stat(&file).unwrap().0, 2));
    }

    #[test]
    fn a_canonical_path_is_the_file_systems() {
        let tmp = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(tmp.path()).unwrap();
        std::fs::create_dir(real.join("d")).unwrap();
        std::fs::write(real.join("d/a.velt"), "a").unwrap();
        #[cfg(unix)]
        let links = {
            std::os::unix::fs::symlink(real.join("d"), real.join("link")).unwrap();
            std::os::unix::fs::symlink(real.join("d/a.velt"), real.join("b.velt")).unwrap();
            vec![real.join("link/a.velt"), real.join("b.velt")]
        };
        #[cfg(not(unix))]
        let links = vec![];
        let own = [real.join("d/a.velt"), real.join("d"), real.join("d/none")];
        let files = [own.to_vec(), links].concat();
        while_files_stay(|| {
            for f in files.iter().chain(&files) {
                let (have, want) = (canonicalize(f), std::fs::canonicalize(f));
                assert_eq!(have.ok(), want.ok(), "{}", f.display());
            }
        });
    }
}
