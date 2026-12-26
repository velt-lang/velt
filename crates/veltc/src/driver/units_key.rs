//! The key std's unit is kept on disk under (`VELT_UNITS_DISK`, velt_sema `units::disk`).

use std::path::{Path, PathBuf};

use super::std_listing::{self, StdFile, StdListing};
use super::{all_std, loader, CheckScope, Session};

/// A toolchain's directory of std's unit, made when it is packaged (`velt cache std-unit`).
const SHIPPED: &str = "lib/std-unit";

/// Set by [`ship`] for the check that makes a toolchain's unit: its key is then the one an
/// installed `velt` looks for ([`shipped_dir`]).
const SHIP: &str = "VELT_UNITS_SHIP";

/// The directory an installed `velt` carries std's unit in: `<prefix>/lib/std-unit`, when the
/// running `velt` is `<prefix>/bin/velt` and its std `<prefix>/std`. What it holds is kept under
/// [`installed_identity`] in place of the compiler's, as an install may change the executable's time.
/// Not asked with the build cache off, as no unit is then, nor by a check that makes a unit.
fn shipped_dir() -> Option<PathBuf> {
    if all_std::making() || all_std::units_dir().is_none() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    let prefix = bin
        .parent()
        .filter(|_| bin.file_name().is_some_and(|b| b == "bin"))?;
    let own_std = loader::std_root()? == prefix.join("std");
    let dir = prefix.join(SHIPPED);
    (own_std && dir.is_dir()).then_some(dir)
}

/// The compiler as a toolchain's unit names it, the same on every machine: its version, and its
/// executable's length, as one built from changed sources has its commit's version line.
fn installed_identity() -> velt_build_cache::Key {
    let exe = std::env::current_exe().and_then(std::fs::metadata);
    let len = exe.map_or(0, |m| m.len());
    let version = crate::build_cache::version_identity();
    velt_build_cache::Key::of(&[&version.0, &len.to_le_bytes()])
}

/// Is a unit of std on disk for any key: in the directory of units, or the toolchain's?
pub(super) fn kept_any() -> bool {
    velt_sema::units_kept_any(shipped_dir().as_deref())
}

/// Does the toolchain carry a unit of its std ([`shipped_dir`])?
pub(crate) fn carried() -> bool {
    shipped_dir().is_some()
}

/// `velt cache std-unit`: what makes a unit in `out` the one of a toolchain, for the environment of
/// the check that makes it. A unit there already is removed.
pub(crate) fn ship(out: &Path) -> std::io::Result<(&'static str, &'static str)> {
    std::fs::create_dir_all(out)?;
    for e in std::fs::read_dir(out)?.flatten() {
        let path = e.path();
        if path
            .extension()
            .is_some_and(|x| x == "unit" || x == "facts")
        {
            std::fs::remove_file(path)?;
        }
    }
    Ok((SHIP, "1"))
}

/// With std checked as a unit of its own (`VELT_UNITS=2`) and kept on disk (`VELT_UNITS_DISK`),
/// the key of this compiler, the build's conditions and std's sources that std's unit and the
/// facts with it are kept under (velt_sema `units::disk`): a build for another target has other
/// modules of std (the conditions select each `#name`'s variant), so a unit of its own. The key
/// has every file of the standard library ([`StdListing`], each `#name` variant too) by its path
/// below the std root and the hash of its contents, and std's import map, which
/// says which file each `#name` is; whatever the load has of std, so a check that loads all of std
/// and one with stubs of what the program does not reach ([`CheckScope::std_stubs`]) give the
/// same key. Found once per session.
///
/// Where the directory of units has none for that key and the toolchain has one for this std
/// ([`shipped_dir`]), the key is the toolchain's: the same, with [`installed_identity`] in place of
/// the compiler's.
pub(super) fn units_std_key(
    sess: &mut Session,
    scope: &CheckScope,
    loaded: &loader::Loaded,
) -> Option<u64> {
    if !scope.units || !velt_sema::units_on_disk() {
        return None;
    }
    if let Some(key) = sess.units_key {
        return Some(key);
    }
    let std = loader::std_root()?;
    let listing = std_listing::StdListing::read(&std)?.into_first_asked();
    let ship = std::env::var_os(SHIP).is_some();
    let (times, contents) = std_contents(&listing, loaded, ship)?;
    let installed = installed_identity();
    let mut h = Keys::new();
    h.own.part(&match ship {
        true => installed.0,
        false => crate::build_cache::compiler_identity().0,
    });
    h.shipped.part(&installed.0);
    let conditions = loaded.state.conditions();
    h.part(&conditions.len().to_le_bytes());
    for condition in conditions {
        h.part(condition.as_bytes());
    }
    h.part(contents.as_bytes());
    // The map says which file each `#name` is under these conditions; it is no module of `files`.
    h.part(&std::fs::read(std.join(vpm::imports::STD_IMPORTS_FILE)).ok()?);
    let (mut key, shipped) = h.finish();
    if let Some(dir) = shipped_dir().filter(|_| velt_sema::units_std_modules(key).is_none()) {
        velt_sema::units_shipped(shipped, &dir);
        if velt_sema::units_std_modules(shipped).is_some() {
            key = shipped;
        }
    }
    sess.units_key = Some(key);
    sess.std_tree = Some(std_listing::StdTree {
        listing: std::sync::Arc::new(listing),
        times,
        contents,
    });
    Some(key)
}

/// The hashes of `listing`'s times and contents. The contents' is the one kept for these times
/// ([`std_listing::kept_contents`]), else made of each file's hash: std's snapshot has those of
/// the files it serves, the memo beside std's unit those of the others ([`HashMemo`]), and a file
/// neither has as it is on disk is read and hashed the same way, so all give the same key.
fn std_contents(
    listing: &StdListing,
    loaded: &loader::Loaded,
    ship: bool,
) -> Option<(String, String)> {
    // `VELT_UNITS_KEY_TRACE`: each file the key is of, with its hash, and how many were read.
    let trace = std::env::var_os("VELT_UNITS_KEY_TRACE").is_some();
    // With the build cache off, every file is read and hashed, as std's snapshot is off then
    // too: an edit that keeps a file's size and time is not missed.
    let dir = (crate::build_cache::root())
        .filter(|_| !ship)
        .and_then(|_| all_std::units_dir());
    let times = listing.times();
    let kept = dir.as_deref().filter(|_| listing.is_settled());
    if let Some(contents) = kept
        .filter(|_| !trace)
        .and_then(|d| std_listing::kept_contents(d, &times))
    {
        return Some((times, contents));
    }
    let mut memo = HashMemo::in_dir(dir.clone());
    let contents = listing.contents(|f| {
        let hash = match f
            .stat
            .and_then(|s| loaded.state.std_file_hash_at(&f.path, s))
        {
            Some(hash) => hash,
            None => memo.hash(f)?,
        };
        if trace {
            eprintln!("velt-units: key part {} {hash}", f.rel);
        }
        Some(hash)
    })?;
    if trace {
        eprintln!("velt-units: key read {} std files", memo.read);
    }
    if let Some(dir) = kept.filter(|_| !memo.changed) {
        std_listing::keep_contents(dir, &times, &contents);
    }
    memo.save(listing);
    Some((times, contents))
}

/// The two keys of one std: for the directory of units, and for the toolchain's.
struct Keys {
    own: velt_build_cache::KeyHasher,
    shipped: velt_build_cache::KeyHasher,
}

impl Keys {
    fn new() -> Keys {
        Keys {
            own: velt_build_cache::KeyHasher::new(),
            shipped: velt_build_cache::KeyHasher::new(),
        }
    }

    fn part(&mut self, bytes: &[u8]) {
        self.own.part(bytes);
        self.shipped.part(bytes);
    }

    fn finish(self) -> (u64, u64) {
        let first = |h: velt_build_cache::KeyHasher| {
            let mut key = [0; 8];
            key.copy_from_slice(&h.finish().0[..8]);
            u64::from_le_bytes(key)
        };
        (first(self.own), first(self.shipped))
    }
}

/// The hashes of std's files that std's snapshot does not hold (those no load served, about two
/// thirds of std for a small program), kept beside std's unit (`VELT_UNITS_DISK/std-file-hashes`)
/// by each file's size and modification time, as the snapshot keeps its own: a file whose size and
/// time are those of its line, and whose time is settled (`vpm::probe::is_settled`, so a write in
/// the same tick can't hide), has the hash of the line and is not read again. Every other file is
/// read and hashed, and its line written. A line is only a memo: a lost or damaged file costs the
/// reads, never a wrong key.
struct HashMemo {
    path: Option<std::path::PathBuf>,
    /// By path below the std root: size, modification time (nanoseconds) and hash.
    known: std::collections::HashMap<String, (u64, u128, String)>,
    /// The lines of the files read or confirmed this time, which replace those in `known`.
    asked: std::collections::HashMap<String, (u64, u128, String)>,
    /// How many files were read and hashed.
    read: usize,
    /// A file read was no longer as it was listed.
    changed: bool,
}

const HASH_MEMO: &str = "std-file-hashes";

impl HashMemo {
    /// The memo in directory `dir`; with none, one that keeps nothing.
    fn in_dir(dir: Option<std::path::PathBuf>) -> HashMemo {
        let path = dir.map(|d| d.join(HASH_MEMO));
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let known = text.as_deref().map(parse_memo).unwrap_or_default();
        HashMemo {
            path,
            known,
            asked: Default::default(),
            read: 0,
            changed: false,
        }
    }

    /// The hash of std file `f` as it was listed.
    fn hash(&mut self, f: &StdFile) -> Option<String> {
        let settled = f.stat.filter(|&(_, time)| vpm::probe::is_settled(time));
        if let Some((size, time)) = settled {
            if let Some((s, t, hash)) = self.known.get(&f.rel) {
                if (*s, *t) == (size, time) {
                    let hash = hash.clone();
                    (self.asked).insert(f.rel.clone(), (size, time, hash.clone()));
                    return Some(hash);
                }
            }
        }
        let hash = vpm::probe::content_hash(&std::fs::read(&f.path).ok()?);
        self.read += 1;
        // Kept only when the file did not change while it was read.
        if vpm::probe::stat(&f.path) != f.stat {
            self.changed = true;
        } else if let Some((size, time)) = settled {
            (self.asked).insert(f.rel.clone(), (size, time, hash.clone()));
        }
        Some(hash)
    }

    /// Write the memo when it differs from the one read: the lines kept of the files `listing`
    /// has, with those of this time in their place. Written to a file of its own first, then moved in place, so
    /// a check that reads it meanwhile sees the old one or the new one whole.
    fn save(self, listing: &StdListing) {
        let Some(path) = self.path else {
            return;
        };
        let mut lines = self.known.clone();
        let has: std::collections::HashSet<&str> =
            (listing.files.iter()).map(|f| f.rel.as_str()).collect();
        lines.retain(|rel, _| has.contains(rel.as_str()));
        lines.extend(self.asked);
        if lines == self.known {
            return;
        }
        let mut lines: Vec<String> = (lines.iter())
            .map(|(rel, (size, time, hash))| format!("{rel}\t{size}\t{time}\t{hash}\n"))
            .collect();
        lines.sort();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&tmp, lines.concat()).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// [`HashMemo`]'s lines: `path\tsize\ttime\thash`; a damaged line is left out.
fn parse_memo(text: &str) -> std::collections::HashMap<String, (u64, u128, String)> {
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let (Some(rel), Some(size), Some(time), Some(hash), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        let (Ok(size), Ok(time)) = (size.parse(), time.parse()) else {
            continue;
        };
        if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            out.insert(rel.to_string(), (size, time, hash.to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{HashMemo, StdFile, StdListing};
    use std::time::{Duration, SystemTime};

    /// `text` written to `dir/name`, its modification time an hour ago (settled).
    fn old_file(dir: &std::path::Path, name: &str, text: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        path
    }

    /// One memo's hash of `path` (`rel`), saved: the hash and how many files it read.
    fn hash_once(dir: &std::path::Path, rel: &str, path: &std::path::Path) -> (String, usize) {
        let mut memo = HashMemo::in_dir(Some(dir.to_path_buf()));
        let listing = StdListing {
            root: dir.to_path_buf(),
            files: vec![StdFile {
                path: path.to_path_buf(),
                rel: rel.to_string(),
                stat: vpm::probe::stat(path),
            }],
        };
        let hash = memo.hash(&listing.files[0]).unwrap();
        let read = memo.read;
        memo.save(&listing);
        (hash, read)
    }

    #[test]
    fn an_unchanged_file_is_hashed_once_and_an_edited_one_again() {
        let tmp = tempfile::tempdir().unwrap();
        let a = old_file(tmp.path(), "a.velt", "export const a = 1;\n");
        let (first, read) = hash_once(tmp.path(), "a.velt", &a);
        assert_eq!(read, 1);
        assert_eq!(first, vpm::probe::content_hash(b"export const a = 1;\n"));
        assert_eq!(hash_once(tmp.path(), "a.velt", &a), (first.clone(), 0));
        // Another size: read again, and the new hash kept.
        let a = old_file(tmp.path(), "a.velt", "export const a = 12;\n");
        let (edited, read) = hash_once(tmp.path(), "a.velt", &a);
        assert_eq!(read, 1);
        assert_ne!(edited, first);
        assert_eq!(hash_once(tmp.path(), "a.velt", &a), (edited, 0));
        // The same size, another time: read again.
        let a = old_file(tmp.path(), "a.velt", "export const a = 13;\n");
        let file = std::fs::File::options().write(true).open(&a).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        let (third, read) = hash_once(tmp.path(), "a.velt", &a);
        assert_eq!(read, 1);
        assert_eq!(third, vpm::probe::content_hash(b"export const a = 13;\n"));
    }

    /// A file written within the last tick (not settled) is hashed but not kept: a write in the
    /// same tick could keep its size and time.
    #[test]
    fn a_file_just_written_is_not_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.velt");
        std::fs::write(&a, "export const a = 1;\n").unwrap();
        assert_eq!(hash_once(tmp.path(), "a.velt", &a).1, 1);
        assert_eq!(hash_once(tmp.path(), "a.velt", &a).1, 1);
    }

    /// A damaged line, or one of a file std no longer has, is left out.
    #[test]
    fn damaged_and_dropped_lines_are_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let a = old_file(tmp.path(), "a.velt", "export const a = 1;\n");
        hash_once(tmp.path(), "a.velt", &a);
        let memo = tmp.path().join(super::HASH_MEMO);
        let kept = std::fs::read_to_string(&memo).unwrap();
        std::fs::write(
            &memo,
            format!("{kept}gone.velt\t1\t2\t{}\nbroken\t1\n", "0".repeat(64)),
        )
        .unwrap();
        let (_, read) = hash_once(tmp.path(), "a.velt", &a);
        assert_eq!(read, 0);
        assert_eq!(std::fs::read_to_string(&memo).unwrap(), kept);
    }
}
