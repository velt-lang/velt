//! The key std's unit is kept on disk under (`VELT_UNITS_DISK`, velt_sema `units::disk`).

use super::{loader, CheckScope, Session};

/// Set by `velt cache std-unit` for the check that makes the unit a toolchain carries: its key is
/// of the compiler's version alone.
pub(crate) const SHIPPED_KEY: &str = "VELT_UNITS_SHIPPED_KEY";

/// With std checked as a unit of its own (`VELT_UNITS=2`) and kept on disk (`VELT_UNITS_DISK`),
/// the key of this compiler, the build's conditions and std's sources that std's unit and the
/// facts with it are kept under (velt_sema `units::disk`): a build for another target has other
/// modules of std (the conditions select each `#name`'s variant), so a unit of its own. Every file of the standard library ([`super::all_std::std_files`], each
/// `#name` variant too) by its path below the std root and the hash of its contents, whatever
/// the load has of std, so a check that loads all of std and one with stubs of what the program
/// does not reach ([`CheckScope::std_stubs`]) give the same key. Found once per session.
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
    let files = super::all_std::std_files_once(sess, &std).ok()?;
    // `VELT_UNITS_KEY_TRACE`: each file the key is of, with its hash, and how many were read.
    let trace = std::env::var_os("VELT_UNITS_KEY_TRACE").is_some();
    // With the build cache off, every file is read and hashed, as std's snapshot is off then
    // too: an edit that keeps a file's size and time is not missed.
    let mut memo = match crate::build_cache::root() {
        Some(_) => HashMemo::open(),
        None => HashMemo::in_dir(None),
    };
    let mut h = velt_build_cache::KeyHasher::new();
    let conditions = loaded.state.conditions();
    h.part(&conditions.len().to_le_bytes());
    for condition in conditions {
        h.part(condition.as_bytes());
    }
    for file in files {
        let rel = file
            .strip_prefix(&std)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        // By the hash of its contents: std's snapshot keeps it with each file it serves (hashing
        // every std file's text again was 3% of a hello world's check), the memo beside std's
        // unit with each other file ([`HashMemo`]); a file neither has as it is on disk is read
        // and hashed the same way, so all give the same key.
        memo.list(&rel);
        let hash = match loaded.state.std_file_hash_kept(&file) {
            Some(hash) => hash,
            None => memo.hash(&rel, &file)?,
        };
        h.part(rel.as_bytes());
        h.part(hash.as_bytes());
        if trace {
            eprintln!("velt-units: key part {rel} {hash}");
        }
    }
    if trace {
        eprintln!("velt-units: key read {} std files", memo.read);
    }
    memo.save();
    let sources = h.finish();
    // The unit this compiler made, else the one its toolchain carries (`velt cache std-unit`),
    // which is its version's: an install may change the executable's time, which the compiler's
    // own identity has.
    let of = |compiler: velt_build_cache::Key| {
        let mut h = velt_build_cache::KeyHasher::new();
        h.part(&compiler.0);
        h.part(&sources.0);
        Some(u64::from_le_bytes(h.finish().0[..8].try_into().ok()?))
    };
    let shipped = of(crate::build_cache::version_identity())?;
    let key = match std::env::var_os(SHIPPED_KEY) {
        Some(_) => shipped,
        None => {
            let own = of(crate::build_cache::compiler_identity())?;
            let toolchain = !velt_sema::units_kept(own) && velt_sema::units_kept(shipped);
            if toolchain {
                shipped
            } else {
                own
            }
        }
    };
    sess.units_key = Some(key);
    Some(key)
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
    /// Every file std has now ([`HashMemo::list`]): a line of a file it no longer has is dropped.
    listed: std::collections::HashSet<String>,
    /// How many files were read and hashed.
    read: usize,
}

const HASH_MEMO: &str = "std-file-hashes";

impl HashMemo {
    /// The memo beside the units made on this machine (`all_std::units_dirs`).
    fn open() -> HashMemo {
        HashMemo::in_dir(super::all_std::units_dirs().into_iter().next())
    }

    /// The memo in directory `dir`; with none, one that keeps nothing.
    fn in_dir(dir: Option<std::path::PathBuf>) -> HashMemo {
        let path = dir.map(|d| d.join(HASH_MEMO));
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let known = text.as_deref().map(parse_memo).unwrap_or_default();
        HashMemo {
            path,
            known,
            asked: Default::default(),
            listed: Default::default(),
            read: 0,
        }
    }

    /// Std has file `rel` (below the std root), whether or not the memo is asked its hash.
    fn list(&mut self, rel: &str) {
        self.listed.insert(rel.to_string());
    }

    /// The hash of std file `file` (`rel` below the std root), noted as read for the build stamp.
    fn hash(&mut self, rel: &str, file: &std::path::Path) -> Option<String> {
        let now = vpm::probe::stat(file);
        let settled = now.filter(|&(_, time)| vpm::probe::is_settled(time));
        if let Some((size, time)) = settled {
            if let Some((s, t, hash)) = self.known.get(rel) {
                if (*s, *t) == (size, time) {
                    vpm::probe::note_read(file, settled, hash.clone());
                    self.asked
                        .insert(rel.to_string(), (size, time, hash.clone()));
                    return Some(hash.clone());
                }
            }
        }
        let text = vpm::probe::read_to_string(file).ok()?;
        let hash = vpm::probe::content_hash(text.as_bytes());
        self.read += 1;
        // Kept only when the file did not change while it was read.
        if let Some((size, time)) = settled.filter(|&s| vpm::probe::stat(file) == Some(s)) {
            self.asked
                .insert(rel.to_string(), (size, time, hash.clone()));
        }
        Some(hash)
    }

    /// Write the memo when it differs from the one read: the lines kept of the files std still
    /// has, with those of this time in their place. Written to a file of its own first, then moved in place, so
    /// a check that reads it meanwhile sees the old one or the new one whole.
    fn save(self) {
        let Some(path) = self.path else {
            return;
        };
        let mut lines = self.known.clone();
        lines.retain(|rel, _| self.listed.contains(rel));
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
    use super::HashMemo;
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
        memo.list(rel);
        let hash = memo.hash(rel, path).unwrap();
        let read = memo.read;
        memo.save();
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
