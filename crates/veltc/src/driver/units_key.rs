//! The key std's unit is kept on disk under (`VELT_UNITS_DISK`, velt_sema `units::disk`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::{all_std, loader, CheckScope, Session};

/// A toolchain's directory of std's unit, made when it is packaged (`velt cache std-unit`).
const SHIPPED: &str = "lib/std-unit";

/// Set by [`ship`] for the check that makes a toolchain's unit: its key is then the one an
/// installed `velt` looks for ([`shipped_dir`]).
const SHIP: &str = "VELT_UNITS_SHIP";

/// The directory an installed `velt` carries std's unit in: `<prefix>/lib/std-unit`, when the
/// running `velt` is `<prefix>/bin/velt` and its std `<prefix>/std`. What it holds is kept under
/// [`installed_identity`] in place of the compiler's, as an install may change the executable's time.
/// Not asked with the build cache off, as no unit is then but for a `--release` build, nor by a check
/// that makes a unit.
fn shipped_dir() -> Option<PathBuf> {
    // One with packages is made over it, in the directory of units.
    let base = velt_sema::units_over_wanted();
    let off = all_std::units_dir().is_none() && !RELEASE.load(Ordering::Relaxed);
    if all_std::making() && !base || off {
        return None;
    }
    carried_dir()
}

/// Is this process's build a `--release` one of an installed toolchain ([`for_release`])?
static RELEASE: AtomicBool = AtomicBool::new(false);

/// The build of `opts`, `release` or not. A `--release` one of an installed toolchain starts from the
/// unit the toolchain carries, also with the build cache off, and from no other: what it makes depends
/// on no cache. One whose toolchain has none to read is made whole, which isn't the same to the byte, so
/// it says so.
pub(super) fn for_release(opts: &super::BuildOptions, release: bool) {
    let installed = prefix().filter(|_| release && !all_std::asked());
    RELEASE.store(installed.is_some(), Ordering::Relaxed);
    let Some(dir) = installed.map(|p| p.join(SHIPPED)) else {
        return;
    };
    // The unit is of this machine's target.
    if opts.target.is_none() && !holds_unit(&dir) {
        unreadable(&dir);
    }
}

/// Does directory `dir` hold a unit, with the facts of it?
fn holds_unit(dir: &Path) -> bool {
    let names: Vec<_> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|e| e.path())
        .collect();
    (["unit", "facts"].iter()).all(|x| names.iter().any(|p| p.extension().is_some_and(|e| e == *x)))
}

/// Is the build one that takes the toolchain's unit alone ([`for_release`])?
pub(super) fn by_the_toolchain() -> bool {
    RELEASE.load(Ordering::Relaxed)
}

/// Says, once, that the toolchain's unit at `path` can't serve the `--release` build.
pub(super) fn unreadable(path: &Path) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        crate::style::warning(&format!(
            "the toolchain's prepared standard library can't be used ({}), so the program is built \
             without it and may differ in its bytes from one another machine builds; install the \
             toolchain again",
            path.display()
        ));
    });
}

/// A `--release` build found the toolchain's unit to be of another std than it loads: an edited one.
pub(super) fn say_unusable(opts: &super::BuildOptions) {
    if let Some(dir) = carried_dir().filter(|_| by_the_toolchain() && opts.target.is_none()) {
        unreadable(&dir);
    }
}

/// After the check of a `--release` build: the toolchain's unit didn't decode.
pub(super) fn say_refused() {
    let refused = velt_sema::units_take_refused_file();
    if let Some(path) = refused.filter(|p| carried_dir().is_some_and(|d| p.starts_with(d))) {
        if by_the_toolchain() {
            unreadable(&path);
        }
    }
}

/// The toolchain's directory, for a `--release` build with no directory of units.
pub(super) fn carried_for_release() -> Option<PathBuf> {
    carried_dir().filter(|_| RELEASE.load(Ordering::Relaxed))
}

/// The directory of [`shipped_dir`], where there is one, whatever is asked.
fn carried_dir() -> Option<PathBuf> {
    let dir = prefix()?.join(SHIPPED);
    dir.is_dir().then_some(dir)
}

/// Where the running `velt` is installed: it is `<prefix>/bin/velt` and its std `<prefix>/std`.
fn prefix() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    let prefix = bin
        .parent()
        .filter(|_| bin.file_name().is_some_and(|b| b == "bin"))?;
    (loader::std_root()? == prefix.join("std")).then(|| prefix.to_path_buf())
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
    carried_dir().is_some()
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
/// has every file of the standard library ([`super::all_std::std_files`], each `#name` variant
/// too) by its path below the std root and the hash of its contents, and std's import map, which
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
    let listed = super::all_std::std_files_once(sess, &std).ok()?;
    // `VELT_UNITS_KEY_TRACE`: each file the key is of, with its hash, and how many were read.
    let trace = std::env::var_os("VELT_UNITS_KEY_TRACE").is_some();
    // With the build cache off, every file is read and hashed, as std's snapshot is off then
    // too: an edit that keeps a file's size and time is not missed.
    let ship = std::env::var_os(SHIP).is_some();
    let memos =
        super::all_std::units_dir().filter(|_| !ship && crate::build_cache::root().is_some());
    let installed = installed_identity();
    let own = match ship {
        true => installed.0,
        false => crate::build_cache::compiler_identity().0,
    };
    // Std's files are the same with and without it, and so is its unit.
    let conditions: Vec<String> = (loaded.state.conditions().iter())
        .filter(|c| *c != vpm::imports::DEVELOPMENT)
        .cloned()
        .collect();
    let conditions = &conditions[..];
    let imports = std::fs::read(std.join(vpm::imports::STD_IMPORTS_FILE)).ok()?;
    let keys = (listed.print.as_ref().zip(memos.as_ref()))
        .map(|(print, dir)| KeyMemo::of(dir, print, [&own, &installed.0], conditions, &imports));
    if let Some((own, shipped)) = keys.as_ref().and_then(KeyMemo::keys) {
        // What the hashes of each file would note (`HashMemo::hash`).
        if let Some(print) = &listed.print {
            vpm::probe::note_tree(&std, print);
        }
        if trace {
            eprintln!("velt-units: key read 0 std files");
        }
        return Some(chosen(sess, own, shipped));
    }
    let mut memo = HashMemo::in_dir(memos);
    let mut h = Keys::new();
    h.own.part(&own);
    h.shipped.part(&installed.0);
    h.part(&conditions.len().to_le_bytes());
    for condition in conditions {
        h.part(condition.as_bytes());
    }
    for (file, _) in &listed.files {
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
        let hash = match loaded.state.std_file_hash_kept(file) {
            Some(hash) => hash,
            None => memo.hash(&rel, file, |stat, hash| {
                loaded.state.std_file_hashed(file, stat, hash);
            })?,
        };
        h.part(rel.as_bytes());
        h.part(hash.as_bytes());
        if trace {
            eprintln!("velt-units: key part {rel} {hash}");
        }
    }
    // The map says which file each `#name` is under these conditions; it is no module of `files`.
    h.part(&imports);
    if trace {
        eprintln!("velt-units: key read {} std files", memo.read);
    }
    memo.save();
    let (own, shipped) = h.finish();
    // Only where no file was changed while it was hashed.
    if let Some(keys) = keys.filter(|_| super::all_std::std_print(&std) == listed.print) {
        keys.keep(own, shipped);
    }
    Some(chosen(sess, own, shipped))
}

/// The key of the session: `own`, or `shipped` where the directory of units has none for `own` and the
/// toolchain has one, or where the build takes the toolchain's alone ([`for_release`]).
fn chosen(sess: &mut Session, own: u64, shipped: u64) -> u64 {
    let mut key = own;
    let alone = by_the_toolchain();
    let wanted = |_: &PathBuf| alone || velt_sema::units_std_modules(key).is_none();
    if let Some(dir) = shipped_dir().filter(wanted) {
        velt_sema::units_shipped(shipped, key, &dir);
        if alone || velt_sema::units_std_modules(shipped).is_some() {
            key = shipped;
        }
    }
    sess.units_key = Some(key);
    key
}

/// The keys of std by the print of its files ([`super::all_std::StdFiles::print`]), kept beside its unit
/// (`VELT_UNITS_DISK/std-keys`): where no file's name, size or time is another, the keys are those of the
/// last time, and none of the 2,000 files is asked for its hash. As sure as the memo of the hashes
/// ([`HashMemo`]), which trusts the same size and time.
struct KeyMemo {
    path: PathBuf,
    /// Of the print and all else the keys are of.
    of: String,
}

/// Std for so many targets, by so many versions of the compiler, has its keys kept.
const KEYS_KEPT: usize = 16;

impl KeyMemo {
    fn of(
        dir: &Path,
        print: &str,
        compilers: [&[u8]; 2],
        conditions: &[String],
        imports: &[u8],
    ) -> KeyMemo {
        let mut h = velt_build_cache::KeyHasher::new();
        h.part(print.as_bytes());
        for part in compilers
            .into_iter()
            .chain(conditions.iter().map(|c| c.as_bytes()))
        {
            h.part(part);
        }
        h.part(imports);
        KeyMemo {
            path: dir.join("std-keys"),
            of: h.finish().hex(),
        }
    }

    /// Its lines: `<of> <own> <shipped>`, the newest last.
    fn lines(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap_or_default()
    }

    fn keys(&self) -> Option<(u64, u64)> {
        let text = self.lines();
        let line = text.lines().find_map(|l| l.strip_prefix(&self.of))?;
        let (own, shipped) = line.trim_start().split_once(' ')?;
        // A line cut short has no end: a part of a key is another key.
        let shipped = shipped.strip_suffix(" .")?;
        Some((own.parse().ok()?, shipped.parse().ok()?))
    }

    /// Written to a file of its own first, then moved in place, as [`HashMemo::save`].
    fn keep(&self, own: u64, shipped: u64) {
        let text = self.lines();
        let others: Vec<&str> = text.lines().filter(|l| !l.starts_with(&self.of)).collect();
        let mut new: String = (others
            .iter()
            .skip(others.len().saturating_sub(KEYS_KEPT - 1)))
        .map(|l| format!("{l}\n"))
        .collect();
        new.push_str(&format!("{} {own} {shipped} .\n", self.of));
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&tmp, new).is_ok() && std::fs::rename(&tmp, &self.path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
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
    /// Every file std has now ([`HashMemo::list`]): a line of a file it no longer has is dropped.
    listed: std::collections::HashSet<String>,
    /// How many files were read and hashed.
    read: usize,
}

const HASH_MEMO: &str = "std-file-hashes";

impl HashMemo {
    /// The memo in directory `dir`, the one of std's unit (`all_std::units_dir`); with none, one that keeps nothing.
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
    /// Only a fresh read of a settled file can also confirm the installed snapshot for a stub.
    fn hash(
        &mut self,
        rel: &str,
        file: &std::path::Path,
        fresh: impl FnOnce((u64, u128), &str),
    ) -> Option<String> {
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
        if let Some((size, time)) =
            settled.filter(|s| s.0 == text.len() as u64 && vpm::probe::stat(file) == Some(*s))
        {
            fresh((size, time), &hash);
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
        let mut fresh = None;
        let hash = memo
            .hash(rel, path, |stat, hash| {
                fresh = Some((stat, hash.to_owned()));
            })
            .unwrap();
        if memo.read == 0 {
            assert!(fresh.is_none(), "a remembered hash confirmed the snapshot");
        } else {
            let saved = memo.asked.get(rel).map(|(s, t, h)| ((*s, *t), h.clone()));
            assert_eq!(fresh, saved);
        }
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
