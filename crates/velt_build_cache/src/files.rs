//! Large entries (at least [`crate::LARGE`] bytes, such as LLVM objects), one file each:
//! `<kind>/large/<first 2 hex digits>/<rest of the hex key>`. A file's modification time is when
//! it was last used. Writes go to a temporary file, then renamed into place, so readers see a
//! whole entry or none. A file starts with a [`HEADER`]: the value's length and checksum,
//! checked on every read, so a file a crash left empty, cut short or zeroed (writes are not
//! synced) or a disk error damaged is a miss (and is removed, so the next build stores the entry
//! again), never wrong code.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::{checksum, Key, HANDED_OUT, TOUCH_EVERY};

/// Bytes before the value: its length (8, little-endian), then its checksum (8).
pub(crate) const HEADER: usize = 16;
/// A path handed out marks its entry used when that is older than this: a small part of
/// [`HANDED_OUT`], so a build gets nearly all of that time.
const MARK_EVERY: Duration = Duration::from_secs(60);

/// The file of `key` under `dir`.
pub(crate) fn path(dir: &Path, key: &Key) -> PathBuf {
    let hex = key.hex();
    dir.join(&hex[..2]).join(&hex[2..])
}

/// The entry under `key`, marking it used. A file that fails its check is removed.
pub(crate) fn get(dir: &Path, key: &Key) -> Option<Vec<u8>> {
    let path = path(dir, key);
    let mut file = fs::File::open(&path).ok()?;
    let meta = file.metadata().ok()?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.read_to_end(&mut bytes).ok()?;
    let Some(value) = checked(bytes) else {
        drop(file);
        let _ = fs::remove_file(&path);
        return None;
    };
    touch_if_old(&path, &meta);
    Some(value)
}

/// Store `value` under `key`, replacing a file that fails its check: what that takes on disk (0
/// when it was there), `None` if it could not be stored.
pub(crate) fn put(dir: &Path, key: &Key, value: &[u8]) -> Option<u64> {
    let path = path(dir, key);
    if fs::read(&path).ok().and_then(checked).is_some() {
        return Some(0);
    }
    write_atomically(&path, &with_header(value)).ok()?;
    Some(blocks(HEADER + value.len()))
}

/// Store `value` under `key` in place of the file there (unless it already holds `value`), as
/// [`put`].
pub(crate) fn replace(dir: &Path, key: &Key, value: &[u8]) -> Option<u64> {
    let path = path(dir, key);
    let same = fs::read(&path)
        .ok()
        .and_then(checked)
        .is_some_and(|v| v == value);
    if !same {
        write_atomically(&path, &with_header(value)).ok()?;
    }
    Some(if same {
        0
    } else {
        blocks(HEADER + value.len())
    })
}

/// Remove `key`'s entry, if any.
pub(crate) fn remove(dir: &Path, key: &Key) {
    let _ = fs::remove_file(path(dir, key));
}

/// File entries (`Cache::put_file`): a plain file, which a linker can read as it is, and beside
/// it a sidecar (`<name>.check`) holding the header. The time of use is the sidecar's: the file
/// itself keeps its size and time for as long as it is cached, so a build that names it as an
/// input (a stamp, a link stamp) sees the same file. Stores, and the removal of an entry that
/// fails its check, happen under the kind's lock (`<kind>/files.lock`), so a reader never
/// removes an entry a writer is half-way through. Gives what [`put`] does.
pub(crate) fn put_file(dir: &Path, key: &Key, src: &Path) -> Option<u64> {
    let path = path(dir, key);
    if check_file(&path) {
        return Some(0);
    }
    let value = fs::read(src).ok()?;
    let _lock = lock(dir).ok()?;
    if check_file(&path) {
        return Some(0);
    }
    let mut header = Vec::with_capacity(HEADER);
    header.extend_from_slice(&(value.len() as u64).to_le_bytes());
    header.extend_from_slice(&checksum(&value).to_le_bytes());
    // Stale halves first: a sidecar of another value must not meet the new file.
    let _ = fs::remove_file(sidecar(&path));
    let stored = write_atomically(&path, &value).is_ok()
        && write_atomically(&sidecar(&path), &header).is_ok();
    (stored && check_file(&path)).then(|| blocks(value.len()) + blocks(HEADER))
}

/// The path of `key`'s file entry when it passes its check (marking it used), else `None`. One
/// that fails is removed, under the lock and after a second look, so a store in progress is
/// waited for rather than undone.
pub(crate) fn path_of(dir: &Path, key: &Key) -> Option<PathBuf> {
    let path = path(dir, key);
    if absent(&path) {
        return None;
    }
    if !check_file(&path) {
        let _lock = lock(dir).ok()?;
        if !check_file(&path) {
            if path.exists() || sidecar(&path).exists() {
                let _ = fs::remove_file(&path);
                let _ = fs::remove_file(sidecar(&path));
            }
            return None;
        }
    }
    // Its user reads the file only later (a linker, at the end of the build), so from here on it
    // stays for [`HANDED_OUT`]. Marked under the lock a collection removes it under: gone by now,
    // it is a miss. (No lock: a cache that can't be written, which nothing is collected from.)
    let side = sidecar(&path);
    if older_than(&fs::metadata(&side).ok()?, MARK_EVERY) {
        let _lock = lock(dir);
        if !path.is_file() {
            return None;
        }
        mark_used(&side);
    }
    Some(path)
}

/// A file entry as [`look`] found it, for [`hand_out`].
pub struct Looked {
    path: PathBuf,
    entry: Entry,
}

enum Entry {
    /// There is none ([`absent`]).
    Absent,
    /// It fails its check.
    Damaged,
    /// It passes; whether its time of use is to be written.
    Good { mark: bool },
}

/// The first half of [`path_of`], which reads the file of `key`'s entry: takes no lock and changes
/// nothing, so many can be looked at at once.
pub(crate) fn look(dir: &Path, key: &Key) -> Looked {
    let path = path(dir, key);
    let side = |path: &Path| check_file(path).then(|| fs::metadata(sidecar(path)).ok())?;
    let entry = match absent(&path) {
        true => Entry::Absent,
        false => side(&path).map_or(Entry::Damaged, |side| Entry::Good {
            mark: older_than(&side, MARK_EVERY),
        }),
    };
    Looked { path, entry }
}

/// The second half: the paths of `keys`' entries as `looked` found them, all marked used under one
/// lock (why under one: [`path_of`]).
pub(crate) fn hand_out(dir: &Path, keys: &[Key], looked: Vec<Looked>) -> Vec<Option<PathBuf>> {
    let mark = |l: &Looked| matches!(l.entry, Entry::Good { mark: true });
    let held = looked.iter().any(mark).then(|| lock(dir));
    let first: Vec<_> = (looked.into_iter())
        .map(|l| match l.entry {
            Entry::Absent => Ok(None),
            Entry::Damaged => Err(()),
            Entry::Good { mark: true } if !l.path.is_file() => Ok(None),
            Entry::Good { mark } => {
                if mark {
                    mark_used(&sidecar(&l.path));
                }
                Ok(Some(l.path))
            }
        })
        .collect();
    drop(held);
    // One that fails its check is looked at again under the lock, and removed.
    (first.into_iter().zip(keys))
        .map(|(found, key)| found.unwrap_or_else(|()| path_of(dir, key)))
        .collect()
}

/// Whether the file entry whose file is `path` may be in the hands of a build that was given its
/// path, by its time of use.
pub(crate) fn in_use(used: SystemTime) -> bool {
    let away = used.elapsed().unwrap_or_else(|future| future.duration());
    away < HANDED_OUT
}

/// For a collection: remove the file entry in `dir` whose file is `path`, unless it was handed out
/// since the collection looked at it.
pub(crate) fn collect_file(dir: &Path, path: &Path) {
    let Ok(_lock) = lock(dir) else {
        return;
    };
    let side = sidecar(path);
    let handed_out = (fs::metadata(&side).and_then(|m| m.modified())).is_ok_and(in_use);
    if !handed_out && fs::remove_file(path).is_ok() {
        let _ = fs::remove_file(side);
    }
}

/// Remove `key`'s file entry, under the lock (a store in progress finishes first): whether there
/// is none now. A file the OS keeps open (a loaded library on Windows) stays, and so does its
/// entry then.
pub(crate) fn remove_file(dir: &Path, key: &Key) -> bool {
    let path = path(dir, key);
    let Ok(_lock) = lock(dir) else {
        return false;
    };
    let gone = match fs::remove_file(&path) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    if gone {
        let _ = fs::remove_file(sidecar(&path));
    }
    gone
}

/// Mark `key`'s file entry used now (an object a link used, say): its sidecar's time.
pub(crate) fn touch(dir: &Path, key: &Key) {
    mark_used(&sidecar(&path(dir, key)));
}

/// When the entry whose file is `path` was last used: its sidecar's time for a file entry, the
/// file's own for a large entry.
pub(crate) fn used(path: &Path, meta: &fs::Metadata) -> SystemTime {
    let side = fs::metadata(sidecar(path)).and_then(|m| m.modified());
    side.or_else(|_| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Is there no file entry whose file is `path`: neither it nor its sidecar? Most of what a build asks
/// for has none (std's functions that no warm-up program has), and then there is nothing to check,
/// to wait for or to remove, so no lock to take. A store writes the file first: one in progress has
/// it already.
fn absent(path: &Path) -> bool {
    let none = |p: &Path| match fs::symlink_metadata(p) {
        Ok(_) => false,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    none(path) && none(&sidecar(path))
}

/// The sidecar of the file entry at `path`, as it is on disk.
pub(crate) fn sidecar_of(path: &Path) -> Option<fs::Metadata> {
    fs::metadata(sidecar(path)).ok()
}

/// Whether the file entry at `path` matches its sidecar.
fn check_file(path: &Path) -> bool {
    let header = fs::read(sidecar(path)).ok();
    let value = header.and_then(|mut bytes| {
        bytes.extend_from_slice(&fs::read(path).ok()?);
        Some(bytes)
    });
    value.and_then(checked).is_some()
}

/// The lock of the file entries in `dir`, held while the returned file is.
fn lock(dir: &Path) -> std::io::Result<fs::File> {
    let path = dir.with_extension("lock");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

/// The sidecar of a file entry.
pub(crate) fn sidecar(path: &Path) -> PathBuf {
    path.with_extension("check")
}

pub(crate) fn is_sidecar(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "check")
}

/// `value` behind its header.
fn with_header(value: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER + value.len());
    bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&checksum(value).to_le_bytes());
    bytes.extend_from_slice(value);
    bytes
}

/// The value of a file's `bytes`, if its header matches it.
fn checked(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    let header = bytes.get(..HEADER)?;
    let len = u64::from_le_bytes(header[..8].try_into().ok()?);
    let check = u64::from_le_bytes(header[8..].try_into().ok()?);
    let value = &bytes[HEADER..];
    if value.len() as u64 != len || checksum(value) != check {
        return None;
    }
    bytes.drain(..HEADER);
    Some(bytes)
}

/// Mark an entry used now when its time of use is older than [`TOUCH_EVERY`].
pub(crate) fn touch_if_old(path: &Path, meta: &fs::Metadata) {
    if older_than(meta, TOUCH_EVERY) {
        mark_used(path);
    }
}

fn older_than(meta: &fs::Metadata, age: Duration) -> bool {
    let time = meta.modified().ok().and_then(|t| t.elapsed().ok());
    time.is_some_and(|t| t > age)
}

fn mark_used(path: &Path) {
    if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// Write `bytes` to a temporary file beside `path`, then rename it into place.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomically_with(path, |f| f.write_all(bytes))
}

/// [`write_atomically`] of what `write` writes.
pub(crate) fn write_atomically_with(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.{}.{n}.tmp", std::process::id()));
    // Not synced: a power loss can leave the renamed file empty, cut short or zeroed, which the
    // header's length and checksum make a miss. A sync per entry (`F_FULLFSYNC` on macOS) cost
    // a first build that stores a few dozen entries a fifth of its time.
    let written = fs::File::create(&tmp).and_then(|mut f| write(&mut f));
    let renamed = written.and_then(|()| fs::rename(&tmp, path));
    if renamed.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    renamed
}

/// What the files under `dir` take on disk.
pub(crate) fn disk_bytes(dir: &Path) -> u64 {
    let sizes = files_under(dir)
        .into_iter()
        .filter_map(|p| fs::metadata(p).ok());
    sizes.map(|m| disk_size(&m)).sum()
}

/// Every file under `dir`, recursively.
pub(crate) fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(d) = pending.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => pending.push(e.path()),
                Ok(_) => files.push(e.path()),
                Err(_) => {}
            }
        }
    }
    files
}

/// The files directly in `dir`.
pub(crate) fn files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    (entries.flatten())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .collect()
}

pub(crate) fn is_temp(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "tmp")
}

/// What a file of `len` bytes takes on most disks.
fn blocks(len: usize) -> u64 {
    (len as u64).div_ceil(4096) * 4096
}

/// What a file takes on disk: its allocated blocks (whole blocks, so a 300-byte file takes 4 KiB
/// on most file systems).
pub(crate) fn disk_size(meta: &fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        std::os::unix::fs::MetadataExt::blocks(meta) * 512
    }
    #[cfg(not(unix))]
    {
        meta.len().div_ceil(4096) * 4096
    }
}
