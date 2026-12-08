//! How the loader names files: their identity for deduplication ([`file_key`]), how messages
//! show them, and which canonical module paths are std's.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use velt_common::std_modules;

/// Whether canonical module path `path` is in the standard library's namespace (`std`, `std/…`).
pub(crate) fn is_std_path(path: &str) -> bool {
    path == "std" || std_modules::is_std(path)
}

/// `file` as shown in a message: relative to its package's root (the directory with
/// `package.velt`), or as given outside a package.
pub(crate) fn shown_in_package(file: &Path) -> String {
    let dir = file.parent().unwrap_or(Path::new(""));
    match vpm::manifest::find_package_root(dir) {
        Some(root) => vpm::relpath::relative(&vpm::relpath::absolute(file), &root),
        None => file.display().to_string(),
    }
}

/// Identity of a file for deduplication (canonical path when it exists). A file that does not
/// exist (a virtual root: the generator host beside std's modules, `velt test`'s harness) is
/// named below its directory's canonical path, so it compares with the keys of real files and
/// of the std root: on Windows a canonical path is a verbatim one (`\\?\C:\…`), and on any
/// system the directory may be reached through a link.
pub(crate) fn file_key(path: &Path) -> PathBuf {
    #[cfg(test)]
    RESOLVED.with(|n| n.set(n.get() + 1));
    if let Ok(p) = std::fs::canonicalize(path) {
        return p;
    }
    let abs = vpm::relpath::absolute(path);
    match (abs.parent(), abs.file_name()) {
        (Some(dir), Some(name)) => std::fs::canonicalize(dir).map_or(abs.clone(), |d| d.join(name)),
        _ => abs,
    }
}

#[cfg(test)]
thread_local! {
    /// How many keys [`file_key`] resolved on this thread (tests count them).
    pub(crate) static RESOLVED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The [`file_key`]s a load found, by path as spelled: one file is named by every import of it,
/// and each key costs a file system round trip per path component (`realpath`). Kept for the
/// whole load, as the directory listings are ([`crate::case::DirNames`]): the files do not move
/// while a program loads. Keyed by the path's bytes with a fast hash: std's snapshot gives it
/// every std file's key at the start of a load, and hashing a `Path` walks its components.
#[derive(Default)]
pub(crate) struct FileKeys {
    found: RefCell<HashMap<OsString, PathBuf, foldhash::fast::RandomState>>,
    /// The std files whose key std's snapshot knows ([`Self::plain_std`]).
    plain: Option<PlainStd>,
}

/// The std root as a load spells it, its real path, and the files below it (as
/// [`crate::std_snapshot::rel_below`] names them) whose key is the real root joined with that
/// name.
struct PlainStd {
    root: PathBuf,
    real_root: PathBuf,
    files: HashSet<Box<str>, foldhash::fast::RandomState>,
}

impl FileKeys {
    /// [`file_key`] of `path`.
    pub(crate) fn of(&self, path: &Path) -> PathBuf {
        if let Some(key) = self.found.borrow().get(path.as_os_str()) {
            return key.clone();
        }
        let key = self.plain_key(path).unwrap_or_else(|| file_key(path));
        self.found
            .borrow_mut()
            .insert(path.as_os_str().to_owned(), key.clone());
        key
    }

    /// Take the key of each of `files` below std root `root` (whose real path is `real_root`) as
    /// the real root joined with its name, without asking the file system (std's snapshot knows
    /// them): looked up when the load asks for one, so a load pays only for the files it reads.
    pub(crate) fn plain_std<'f>(
        &mut self,
        root: &Path,
        real_root: &Path,
        files: impl Iterator<Item = &'f str>,
    ) {
        self.plain = Some(PlainStd {
            root: root.to_path_buf(),
            real_root: real_root.to_path_buf(),
            files: files.map(Box::from).collect(),
        });
    }

    /// `path`'s key when it is one of the std files [`Self::plain_std`] took.
    fn plain_key(&self, path: &Path) -> Option<PathBuf> {
        let plain = self.plain.as_ref()?;
        let rel = crate::std_snapshot::rel_below(&plain.root, path)?;
        plain
            .files
            .contains(rel.as_str())
            .then(|| plain.real_root.join(rel))
    }
}

/// How a message names `file`, a candidate for an import in directory `dir`: relative to `dir`
/// for relative (and path alias) imports (`dup.ts`, `../lib/x.velt`), the full path otherwise.
pub(crate) fn shown_path(file: &Path, dir: &Path, relative: bool) -> String {
    if relative {
        vpm::relpath::relative(file, dir)
    } else {
        file.display().to_string()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn keys_are_found_once_per_load() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap();
        let (real, link) = (dir.join("real.velt"), dir.join("link.velt"));
        std::fs::write(&real, "").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let keys = FileKeys::default();
        assert_eq!(keys.of(&link), real);
        assert_eq!(keys.of(&dir.join("sub/../real.velt")), real);
        // The key stays what the load found first.
        std::fs::remove_file(&link).unwrap();
        assert_eq!(file_key(&link), link);
        assert_eq!(keys.of(&link), real);
    }
}
