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
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Size and modification time (`crate::probe::stat`).
pub type Stat = Option<(u64, u128)>;

#[derive(Default)]
struct Known {
    /// Directories by their absolute path: the canonical one (`None`: there is none).
    dirs: HashMap<PathBuf, Option<PathBuf>>,
    /// Whether the directory (the second) below a package's root (the first) is past that
    /// package's boundary (`crate::graph`).
    past: HashMap<(PathBuf, PathBuf), bool>,
    stats: HashMap<PathBuf, Stat>,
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

/// [`crate::probe::stat`] of `path`, as it was when first asked for.
pub fn stat(path: &Path) -> Stat {
    once(
        |k| &mut k.stats,
        || path.to_path_buf(),
        || crate::probe::stat(path),
    )
}

/// Each path [`stat`] was asked while files stay, with its answer.
pub fn each_stat(mut f: impl FnMut(&Path, Stat)) {
    KNOWN.with(|k| {
        for (path, stat) in k.borrow().iter().flat_map(|k| &k.stats) {
            f(path, *stat);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
