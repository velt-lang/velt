//! Every file of the standard library with its size and time, listed once per build. A check by
//! units depends on all of std: the key its unit is kept under ([`super::units_key`]) and the
//! build stamp ([`super::stamp`]) name every file, and the stubs of what the program doesn't
//! load ([`super::all_std::add_stubs`]) are of files that are as they were listed.
//!
//! A listing's sizes and times have one hash ([`StdListing::times`]), and the contents of its files
//! another ([`StdListing::contents`]). The contents' is kept beside std's unit by the times', so
//! while no file changed, nothing is asked file by file but its size and time.

use std::path::{Path, PathBuf};

use vpm::probe;

/// Size and modification time ([`probe::stat`]).
pub(crate) type Stat = (u64, u128);

/// One file of std.
pub(crate) struct StdFile {
    pub path: PathBuf,
    /// Its path below the root, with `/`.
    pub rel: String,
    /// `None` when it was gone again.
    pub stat: Option<Stat>,
}

/// The files of a standard library (its tests and its import map aside), in the order of
/// [`super::all_std::std_files`].
pub(crate) struct StdListing {
    pub root: PathBuf,
    pub files: Vec<StdFile>,
}

/// A listing with the hashes of its times and of its contents, as the build stamp has it.
#[derive(Clone)]
pub(crate) struct StdTree {
    pub listing: std::sync::Arc<StdListing>,
    pub times: String,
    pub contents: String,
}

impl StdListing {
    /// The files below `root` now; `None` when a directory can't be read.
    pub fn read(root: &Path) -> Option<StdListing> {
        let mut files = vec![];
        walk(root, "", &mut files)?;
        Some(StdListing {
            root: root.to_path_buf(),
            files,
        })
    }

    /// The listing with the size and time each file the build read before had then: the text the
    /// build has of it is of that time.
    pub fn into_first_asked(mut self) -> StdListing {
        vpm::steady::each_stat(|path, stat| {
            if let Some(at) = self.position(path) {
                self.files[at].stat = stat;
            }
        });
        self
    }

    /// Where `path`, spelled as the listing spells it, is in it.
    fn position(&self, path: &Path) -> Option<usize> {
        let rel = super::all_std::rel_below(&self.root, path)?;
        let by_parts = |f: &StdFile| f.rel.split('/').cmp(rel.split('/'));
        self.files.binary_search_by(by_parts).ok()
    }

    /// Was file `path` listed with size and time `stat`?
    pub fn has(&self, path: &Path, stat: Stat) -> bool {
        (self.position(path)).is_some_and(|at| self.files[at].stat == Some(stat))
    }

    /// The hash of the files' names, sizes and times.
    pub fn times(&self) -> String {
        let mut all = Vec::with_capacity(self.files.len() * 64);
        for f in &self.files {
            all.extend_from_slice(f.rel.as_bytes());
            all.push(0);
            let (size, time) = f.stat.unwrap_or((u64::MAX, 0));
            all.extend_from_slice(&size.to_le_bytes());
            all.extend_from_slice(&time.to_le_bytes());
        }
        probe::content_hash(&all)
    }

    /// Was every file last changed before `time`, so that its size and time tell its contents?
    pub fn older_than(&self, time: u128) -> bool {
        (self.files.iter()).all(|f| f.stat.is_some_and(|(_, t)| t < time))
    }

    /// [`Self::older_than`] the coarsest tick of a file system's clock ([`probe::is_settled`]).
    pub fn is_settled(&self) -> bool {
        let latest = self.files.iter().map(|f| f.stat.map(|(_, t)| t));
        // `None` is the least: a file that is gone settles nothing.
        latest.clone().all(|t| t.is_some()) && latest.flatten().max().is_none_or(probe::is_settled)
    }

    /// The hash of the files' names and contents, each file's by `hash_of`.
    pub fn contents(&self, mut hash_of: impl FnMut(&StdFile) -> Option<String>) -> Option<String> {
        let mut all = String::with_capacity(self.files.len() * 112);
        for f in &self.files {
            all.push_str(&f.rel);
            all.push('\0');
            all.push_str(&hash_of(f)?);
        }
        Some(probe::content_hash(all.as_bytes()))
    }
}

impl StdTree {
    /// Its entry in a build stamp: `tree <times> <contents>`, and the root.
    pub fn entry(&self) -> (String, PathBuf) {
        let root = vpm::relpath::absolute(&self.listing.root);
        (format!("tree {} {}", self.times, self.contents), root)
    }
}

/// Does the std at `root` still have the contents an [`StdTree::entry`] of a stamp written at
/// `written` names? By the files' sizes and times when they are the entry's and older than the
/// stamp, else by reading them all.
pub(super) fn entry_holds(root: &Path, times: &str, contents: &str, written: Option<u128>) -> bool {
    let Some(now) = StdListing::read(root) else {
        return false;
    };
    let same = written.is_some_and(|w| now.older_than(w)) && now.times() == times;
    let read = |f: &StdFile| Some(probe::content_hash(&std::fs::read(&f.path).ok()?));
    same || now.contents(read).as_deref() == Some(contents)
}

/// Adds the files of std directory `dir` (`rel` below the root, ending in `/`; the root: empty):
/// the walk of [`crate::commands::test::discover::source_files`], which doesn't follow links to
/// directories and leaves out hidden directories, build outputs and nested packages.
fn walk(dir: &Path, rel: &str, files: &mut Vec<StdFile>) -> Option<()> {
    let mut entries = vec![];
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        entries.push((e.file_name().into_string().ok(), e));
    }
    let named = |name: &str| entries.iter().any(|(n, _)| n.as_deref() == Some(name));
    if !rel.is_empty() && vpm::sources::MANIFESTS.iter().any(|m| named(m)) {
        return Some(());
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, e) in entries {
        // No std file has a name that isn't UTF-8.
        let Some(name) = name else { continue };
        let kind = e.file_type().ok()?;
        let path = e.path();
        if kind.is_dir() {
            if vpm::sources::may_walk_into(&name) {
                walk(&path, &format!("{rel}{name}/"), files)?;
            }
        } else if super::all_std::is_std_file(&name)
            && !(rel.is_empty() && name == vpm::imports::STD_IMPORTS_FILE)
            && !(kind.is_symlink() && path.is_dir())
        {
            files.push(StdFile {
                rel: format!("{rel}{name}"),
                stat: probe::stat(&path),
                path,
            });
        }
    }
    Some(())
}

/// The file beside std's unit that keeps the contents' hash by the times' of the last few
/// listings, newest first: `<times> <contents>`.
const TREES: &str = "std-trees";

/// How many: one for each std in use at once (a source tree's, a toolchain's).
const TREES_KEPT: usize = 8;

/// The contents' hash kept in directory `dir` for a listing whose times hash to `times`.
pub(super) fn kept_contents(dir: &Path, times: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(TREES)).ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix(times))?;
    let contents = line.strip_prefix(' ')?;
    let whole = contents.len() == 64 && contents.bytes().all(|b| b.is_ascii_hexdigit());
    whole.then(|| contents.to_string())
}

/// Keeps `contents` for `times` in `dir`. Only for a listing that is settled and whose files
/// were hashed as they were listed. Moved into place whole; a lost line costs the next build the
/// hashing.
pub(super) fn keep_contents(dir: &Path, times: &str, contents: &str) {
    let path = dir.join(TREES);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut text = format!("{times} {contents}\n");
    for line in (old.lines().filter(|l| !l.starts_with(times))).take(TREES_KEPT - 1) {
        text.push_str(line);
        text.push('\n');
    }
    let _ = std::fs::create_dir_all(dir);
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
#[path = "std_listing_tests.rs"]
mod tests;
