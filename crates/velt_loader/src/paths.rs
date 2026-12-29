//! How the loader names files: their identity for deduplication ([`file_key`]), how messages
//! show them, and which canonical module paths are std's.

use foldhash::{HashMap, HashSet};
use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use velt_common::shown::shown;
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
        None => shown(file).to_string(),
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
///
/// A directory's files share its canonical path: a file its listing names exactly as spelled,
/// and not as a link, is keyed below the directory's key, with no `realpath` of its own. (A
/// name spelled in another case or normalization than on disk, or a link, takes the
/// `realpath`, which spells it as on disk.)
#[derive(Default)]
pub(crate) struct FileKeys {
    found: RefCell<HashMap<OsString, PathBuf>>,
    /// The std files whose key std's snapshot knows ([`Self::plain_std`]).
    plain: Option<PlainStd>,
    /// By directory as spelled: its canonical path and the names of its entries that are not
    /// links (`None`: it has no canonical path, or cannot be listed).
    dirs: RefCell<HashMap<PathBuf, Option<Listing>>>,
}

/// A directory's canonical path and the names of its entries that are not links.
struct Listing {
    canonical: PathBuf,
    plain: HashSet<OsString>,
}

/// The std root as a load spells it, its real path, and the files below it (as
/// [`crate::std_snapshot::rel_below`] names them) whose key is the real root joined with that
/// name.
struct PlainStd {
    root: PathBuf,
    real_root: PathBuf,
    files: HashSet<Box<str>>,
}

impl FileKeys {
    /// [`file_key`] of `path`.
    pub(crate) fn of(&self, path: &Path) -> PathBuf {
        if let Some(key) = self.found.borrow().get(path.as_os_str()) {
            return key.clone();
        }
        let key = (self.plain_key(path))
            .or_else(|| self.below_dir(path))
            .unwrap_or_else(|| file_key(path));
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

    /// `path`'s key as its directory's key and its name, when the directory lists that name as
    /// it is spelled and not as a link.
    fn below_dir(&self, path: &Path) -> Option<PathBuf> {
        let Some(Component::Normal(name)) = path.components().next_back() else {
            return None;
        };
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty())?;
        let mut dirs = self.dirs.borrow_mut();
        let listing = dirs.entry(dir.to_path_buf()).or_insert_with(|| list(dir));
        let listing = listing.as_ref()?;
        listing
            .plain
            .contains(name)
            .then(|| listing.canonical.join(name))
    }
}

/// [`Listing`] of `dir`. Not noted for the build stamp: a key is not an input (as `realpath`
/// is not one), and the names a build depends on are noted where it probes them.
fn list(dir: &Path) -> Option<Listing> {
    let canonical = std::fs::canonicalize(dir).ok()?;
    let plain = (std::fs::read_dir(&canonical).ok()?)
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()))
        .map(|e| e.file_name())
        .collect();
    Some(Listing { canonical, plain })
}

/// How a message names `file`, a candidate for an import in directory `dir`: relative to `dir`
/// for relative (and path alias) imports (`dup.ts`, `../lib/x.velt`), the full path otherwise.
pub(crate) fn shown_path(file: &Path, dir: &Path, relative: bool) -> String {
    if relative {
        vpm::relpath::relative(file, dir)
    } else {
        shown(file).to_string()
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

    /// A key found below its directory's is the one `realpath` finds: for a plain file, a link
    /// (whose key is its target's), a name spelled in another case (on a file system that
    /// ignores case, the key is the name on disk), a directory reached through a link, and a
    /// path through `..`.
    #[cfg(unix)]
    #[test]
    fn keys_below_a_directory_are_the_realpath() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("pkg");
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("main.velt"), "").unwrap();
        std::fs::write(dir.join("sub/util.velt"), "").unwrap();
        std::os::unix::fs::symlink(dir.join("sub/util.velt"), dir.join("link.velt")).unwrap();
        std::os::unix::fs::symlink(dir.join("sub"), dir.join("alias")).unwrap();
        let ignores_case = dir.join("MAIN.velt").exists();
        let keys = FileKeys::default();
        let paths = [
            dir.join("main.velt"),
            dir.join("link.velt"),
            dir.join("MAIN.velt"),
            dir.join("alias/util.velt"),
            dir.join("sub/../main.velt"),
            dir.join("sub/util.velt"),
            dir.join("sub"),
            dir.join("missing.velt"),
        ];
        for p in &paths {
            assert_eq!(keys.of(p), file_key(p), "{}", p.display());
        }
        let real = std::fs::canonicalize(dir.join("sub/util.velt")).unwrap();
        assert_eq!(keys.of(&dir.join("link.velt")), real);
        assert_eq!(keys.of(&dir.join("alias/util.velt")), real);
        if ignores_case {
            let on_disk = std::fs::canonicalize(dir.join("main.velt")).unwrap();
            assert_eq!(keys.of(&dir.join("MAIN.velt")), on_disk);
        }
    }
}
