//! The tree checksum of a fetched tree (a git checkout, an extracted archive), without reading
//! the whole tree on every build. A fetched source is checked against the lock on every use
//! (#2367 section 1), and [`crate::git::tree_checksum`] reads every byte: a Vue-sized dependency
//! made a no-op `velt build` take nine times its instructions.
//!
//! A stamp records the checksum with a fingerprint of the tree's metadata: each file's path,
//! type, size and modification time, and on Unix its inode change time, which changes on every
//! write and can't be set back by the file's owner. While the fingerprint matches, the stamp's
//! checksum stands for the tree; any edit, even one that restores the size and the modification
//! time, changes the fingerprint on Unix, and the tree is hashed again. On Windows, which has no
//! inode change time, an edit that restores both the length and the modification time would go
//! unseen until the stamp is removed: the cache is the user's own, and such an edit is
//! deliberate.
//!
//! A build looks only at the tree's directories ([`TreeCheck::Directories`]): their times change
//! when a file is added, removed or renamed, and checking them costs a few `stat` calls where
//! every file's costs one per file (+39% on a no-op build with a Vue-sized dependency, against a
//! ±3% budget). An edit in place is then caught whenever the program is loaded again, by a build
//! that is no longer a no-op and by `velt check`, before anything is read
//! ([`crate::PackageGraph::verify_fetched`], every file). `velt install` (and `update`, `add`)
//! reads every byte, whatever a stamp says. An edit to a file the program never reads leaves a
//! no-op build a no-op. Stamps live outside the trees (`<cache>/stamps/`), so they are never part of what they
//! describe.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// How much of a stamped tree is looked at to decide that it is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TreeCheck {
    /// Every file's metadata: any edit is caught.
    Files,
    /// Only the directories': a file added, removed or renamed is caught, an edit in place
    /// only by the next [`TreeCheck::Files`]. What a build uses, so that a fetched dependency
    /// costs a no-op build a few `stat` calls rather than one per file.
    Directories,
}

/// What a stamp records.
struct Stamp {
    checksum: String,
    files: String,
    dirs: String,
    /// The tree's directories, relative (`.` for its root).
    dir_list: Vec<String>,
}

impl Stamp {
    fn read(path: &Path) -> Option<Stamp> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut lines = text.lines();
        Some(Stamp {
            checksum: lines.next()?.to_string(),
            files: lines.next()?.to_string(),
            dirs: lines.next()?.to_string(),
            dir_list: lines.map(String::from).collect(),
        })
    }

    fn write(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let text = format!(
            "{}\n{}\n{}\n{}\n",
            self.checksum,
            self.files,
            self.dirs,
            self.dir_list.join("\n")
        );
        let _ = std::fs::write(path, text);
    }
}

/// The [`crate::git::tree_checksum`] of `dir`, from its stamp under `cache` while the tree is
/// unchanged, as far as `depth` looks. With `expected` (the lock's), a different checksum is an
/// error that `mismatch` words. `check` (what else a tree must pass, such as its links staying
/// inside) runs whenever the tree is read in full: a stamped tree passed it when it was stamped,
/// and a change that could make it fail changes the fingerprint.
fn checksum(
    cache: &Path,
    dir: &Path,
    (expected, depth): (Option<&str>, TreeCheck),
    mismatch: impl FnOnce(&str, &str) -> String,
    check: impl FnOnce() -> Result<(), String>,
) -> Result<String, String> {
    let path = stamp_path(cache, dir);
    let stamp = Stamp::read(&path);
    if let (TreeCheck::Directories, Some(stamp)) = (depth, &stamp) {
        if dirs_fingerprint(dir, &stamp.dir_list).as_deref() == Ok(stamp.dirs.as_str()) {
            return compare(stamp.checksum.clone(), expected, mismatch);
        }
    }
    // Both fingerprints before the tree is read: a change while it is read is then a change
    // since the stamp, not one the stamp says was checked.
    let (files, dir_list, newest) = fingerprint(dir)?;
    let dirs = dirs_fingerprint(dir, &dir_list)?;
    let actual = match stamp.filter(|s| s.files == files) {
        Some(s) => s.checksum,
        None => {
            check()?;
            crate::git::tree_checksum(dir)?
        }
    };
    let actual = compare(actual, expected, mismatch)?;
    // Only a checksum the lock agrees with (or that nothing locked yet) is stamped, and only
    // when no entry changed within the times' resolution of now (as git's "racily clean"
    // rule): an edit in that window would leave the times as they were stamped. A failed write
    // only costs the next build a full read.
    if !is_racy(newest) {
        let stamp = Stamp {
            checksum: actual.clone(),
            files,
            dirs,
            dir_list,
        };
        stamp.write(&path);
    }
    Ok(actual)
}

/// How close to now an entry's time may be for the tree to be stamped: FAT and HFS+ keep times
/// to 2 s.
const RACY: std::time::Duration = std::time::Duration::from_secs(3);

/// Whether `newest` (the latest time of any entry, in nanoseconds since the epoch) is within
/// [`RACY`] of now.
fn is_racy(newest: u128) -> bool {
    #[cfg(test)]
    if tests::NO_RACY_WINDOW.with(std::cell::Cell::get) {
        return false;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    #[cfg(test)]
    let now = now + tests::CLOCK_AHEAD.with(std::cell::Cell::get).as_nanos();
    newest + RACY.as_nanos() > now
}

fn compare(
    actual: String,
    expected: Option<&str>,
    mismatch: impl FnOnce(&str, &str) -> String,
) -> Result<String, String> {
    match expected {
        Some(expected) if actual != expected => Err(mismatch(expected, &actual)),
        _ => Ok(actual),
    }
}

/// `<cache>/stamps/<sha256 of the tree's path>`.
fn stamp_path(cache: &Path, dir: &Path) -> PathBuf {
    let hash = Sha256::digest(dir.to_string_lossy().as_bytes());
    let name: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    cache.join("stamps").join(name)
}

/// What a fetched directory is, which says how its checksum is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TreeKind {
    /// A git checkout or an archive's package directory: every entry, with stamps.
    Tree,
    /// A registry package: the files a package publishes ([`crate::contents::checksum`]).
    Package,
    /// A prebuilt native bundle ([`crate::native::bundle::checksum`]).
    Native,
}

/// A fetched directory with the checksum its lock holds. A tree is checked file by file whenever
/// the program is loaded again ([`Fetched::verify`]): that reads files anyway, and an edit in
/// place must not reach it. A no-op build looks only at its directories
/// ([`TreeCheck::Directories`]). The small packages and bundles of a registry are read in full
/// each time the project is opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    pub kind: TreeKind,
    pub dir: PathBuf,
    pub checksum: String,
    /// What to delete to fetch the tree again: the git checkout, or the archive's raw tree
    /// (`dir` is a directory inside it, which the archive's record would still vouch for).
    pub fetched_at: PathBuf,
    /// `Locations::cache`, where the stamps are.
    pub cache: PathBuf,
}

impl Fetched {
    /// `Err` unless the tree still has its locked checksum, every file's metadata compared
    /// with the stamp (and the bytes read when it differs). A registry's package or bundle was
    /// read when the project was opened.
    pub fn verify(&self) -> Result<(), String> {
        match self.kind {
            TreeKind::Tree => self.check(TreeCheck::Files),
            TreeKind::Package | TreeKind::Native => Ok(()),
        }
    }

    /// `Err` unless the directory has its locked checksum, as far as `depth` looks at a tree.
    pub(crate) fn check(&self, depth: TreeCheck) -> Result<(), String> {
        let mismatch = |expected: &str, actual: &str| {
            format!(
                "`{}` changed since it was fetched: velt.lock.json has {expected}, it hashes to {actual} (delete `{}` to fetch it again)",
                self.dir.display(),
                self.fetched_at.display()
            )
        };
        let expected = Some(self.checksum.as_str());
        let actual = match self.kind {
            TreeKind::Tree => {
                let links = || crate::git::check_links(&self.dir);
                let expected = (expected, depth);
                return checksum(&self.cache, &self.dir, expected, mismatch, links).map(drop);
            }
            TreeKind::Package => crate::contents::checksum(&self.dir)?,
            TreeKind::Native => crate::native::bundle::checksum(&self.dir)?,
        };
        compare(actual, expected, mismatch).map(drop)
    }
}

/// A hash of every entry's name, type, size and times, in the order the directories list them:
/// that order is stable while a directory is unchanged, and if it does change, the fingerprint
/// differs and the tree is read in full once, which is only slower. Bytes are hashed as they
/// are, with no text formatting or sorting: this runs on every build.
fn fingerprint(dir: &Path) -> Result<(String, Vec<String>, u128), String> {
    let mut hasher = Meta::default();
    let mut dirs = vec![".".to_string()];
    let mut newest = 0;
    walk(dir, "", &mut hasher, (&mut dirs, &mut newest))?;
    let root = std::fs::symlink_metadata(dir)
        .map_err(|e| format!("cannot read `{}`: {e}", dir.display()))?;
    newest = newest.max(latest(&root));
    Ok((hex(hasher), dirs, newest))
}

/// A hash of the times of `dir`'s directories `dirs` (relative): a directory's times change
/// when an entry is added, removed or renamed in it.
fn dirs_fingerprint(dir: &Path, dirs: &[String]) -> Result<String, String> {
    let mut hasher = Meta::default();
    for rel in dirs {
        let path = dir.join(rel);
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
        if !meta.is_dir() {
            return Err(format!("`{}` is no longer a directory", path.display()));
        }
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update(times(&meta));
    }
    Ok(hex(hasher))
}

/// The hash of a fingerprint. It only compares a tree with its own earlier state on this
/// machine, and anyone who can edit the tree can edit its stamp, so it needs no cryptographic
/// hash: SHA-256 took about one block per entry, +5.7% on `velt check` with a 5,000-file
/// dependency. Two SipHash-1-3 runs with different first bytes give 128 bits. A Rust release
/// that changes `DefaultHasher` only misses each stamp once.
struct Meta([std::hash::DefaultHasher; 2]);

impl Default for Meta {
    fn default() -> Self {
        let mut pair = [
            std::hash::DefaultHasher::new(),
            std::hash::DefaultHasher::new(),
        ];
        std::hash::Hasher::write_u8(&mut pair[1], 1);
        Meta(pair)
    }
}

impl Meta {
    fn update(&mut self, bytes: impl AsRef<[u8]>) {
        for h in &mut self.0 {
            std::hash::Hasher::write(h, bytes.as_ref());
        }
    }
}

fn hex(hasher: Meta) -> String {
    let [a, b] = hasher.0.map(|h| std::hash::Hasher::finish(&h));
    format!("{a:016x}{b:016x}")
}

fn walk(
    dir: &Path,
    rel: &str,
    hasher: &mut Meta,
    (dirs, newest): (&mut Vec<String>, &mut u128),
) -> Result<(), String> {
    let read =
        std::fs::read_dir(dir).map_err(|e| format!("cannot read `{}`: {e}", dir.display()))?;
    for entry in read {
        let entry = entry.map_err(|e| format!("cannot read `{}`: {e}", dir.display()))?;
        // `DirEntry::metadata` doesn't follow a link.
        let meta = entry
            .metadata()
            .map_err(|e| format!("cannot read `{}`: {e}", entry.path().display()))?;
        let kind: u8 = match () {
            _ if meta.file_type().is_symlink() => b'l',
            _ if meta.is_dir() => b'd',
            _ => b'f',
        };
        hasher.update(entry.file_name().as_encoded_bytes());
        hasher.update([0, kind]);
        // Redundant on Unix, where every write changes the inode change time; where there is
        // none (Windows), an edit that restores the modification time still changes the size
        // unless it keeps the length too.
        hasher.update(meta.len().to_le_bytes());
        hasher.update(times(&meta));
        *newest = (*newest).max(latest(&meta));
        if kind == b'd' {
            let name = entry.file_name().to_string_lossy().into_owned();
            let child = match rel.is_empty() {
                true => name,
                false => format!("{rel}/{name}"),
            };
            dirs.push(child.clone());
            // A file moved between directories changes their times, so no level marker is needed.
            walk(&entry.path(), &child, hasher, (dirs, newest))?;
        }
    }
    Ok(())
}

/// The later of the modification and (on Unix) inode change times, in nanoseconds.
fn latest(meta: &std::fs::Metadata) -> u128 {
    let t = times(meta);
    let modified = u128::from_le_bytes(t[..16].try_into().unwrap_or_default());
    let changed = i128::from_le_bytes(t[16..].try_into().unwrap_or_default()).max(0) as u128;
    modified.max(changed)
}

/// The modification time, and on Unix the inode change time, in nanoseconds.
fn times(meta: &std::fs::Metadata) -> [u8; 32] {
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        (meta.ctime() as i128) * 1_000_000_000 + meta.ctime_nsec() as i128
    };
    #[cfg(not(unix))]
    let changed = 0i128;
    let mut out = [0; 32];
    out[..16].copy_from_slice(&modified.to_le_bytes());
    out[16..].copy_from_slice(&changed.to_le_bytes());
    out
}

#[cfg(test)]
mod tests;
