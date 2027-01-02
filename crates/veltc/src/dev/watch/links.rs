//! Watched files that are symbolic links: a save of the file a link leads to is reported in that
//! file's directory, which no watched file's name says.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// How many links in a row are followed, as many as Linux does.
const MAX_LINKS: usize = 40;

/// The watched links and what they lead to: each link, each file on the way and the last, in its
/// directory's canonical spelling, with the watched files that lead there. The link itself too: a
/// notification may name it otherwise than the build did (`main.velt`, by its whole path), and
/// following it to compare gives the file it leads to by then.
#[derive(Default)]
pub(super) struct Links(BTreeMap<PathBuf, BTreeSet<PathBuf>>);

impl Links {
    /// Those among the watched `files`.
    pub(super) fn of<'a>(files: impl Iterator<Item = &'a PathBuf>) -> Links {
        let mut links = Links::default();
        for file in files {
            let mut at = file.clone();
            for _ in 0..MAX_LINKS {
                let Some(next) = step(&at) else { break };
                if at == *file {
                    let own = in_canonical_dir(file).unwrap_or_else(|| file.clone());
                    links.0.entry(own).or_default().insert(file.clone());
                }
                (links.0.entry(next.clone()).or_default()).insert(file.clone());
                at = next;
            }
        }
        links
    }

    /// The directories to watch for them, but for those `watched` has under any spelling.
    pub(super) fn dirs(&self, watched: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
        if self.0.is_empty() {
            return BTreeSet::new();
        }
        let watched: BTreeSet<PathBuf> = (watched.iter())
            .filter_map(|d| std::fs::canonicalize(d).ok())
            .collect();
        (self.0.keys())
            .filter_map(|f| f.parent())
            .filter(|d| !watched.contains(*d))
            .map(Path::to_path_buf)
            .collect()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Is the watched `file` known to be a link?
    pub(super) fn has(&self, file: &Path) -> bool {
        self.0.values().any(|files| files.contains(file))
    }

    /// The watched files that lead to `path`, as a notification names it.
    pub(super) fn to(&self, path: &Path) -> Vec<PathBuf> {
        if self.0.is_empty() {
            return vec![];
        }
        let found = in_canonical_dir(path).and_then(|p| self.0.get(&p));
        found.into_iter().flatten().cloned().collect()
    }
}

/// Is `path` a symbolic link?
pub(super) fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// The file that `path` leads to directly, if it is a link.
fn step(path: &Path) -> Option<PathBuf> {
    let target = std::fs::read_link(path).ok()?;
    // (An absolute target replaces the directory.)
    in_canonical_dir(&path.parent()?.join(target))
}

/// `path` with its directory's canonical spelling, itself not followed.
fn in_canonical_dir(path: &Path) -> Option<PathBuf> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    let dir = std::fs::canonicalize(dir.unwrap_or(Path::new("."))).ok()?;
    Some(dir.join(path.file_name()?))
}
