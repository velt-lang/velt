//! std's snapshot: the std files a load reads, kept in one file of the build cache per std root,
//! so a load checks each file with one `stat` instead of opening, reading and resolving it, and
//! takes its parse from the snapshot too. On macOS and Windows, where opening a file and
//! resolving its real path cost ten or more times a `stat`, this is most of the time a `velt
//! check` of a small program spends loading.
//!
//! - An entry is a std file as a load read it: its path below the std root, its size and
//!   modification time then, the hash of its contents ([`vpm::probe::content_hash`], what a
//!   build stamp notes of a file read), its source, its parse ([`velt_syntax::encode_module`])
//!   and whether its real path is the std root's real path joined with that path (no link on the
//!   way, so the loader's file key needs no `realpath`).
//! - An entry is served only while the file has the size and time it had: an edited std file
//!   in a source checkout is read and parsed again, never served stale. Only files whose time is
//!   settled are stored (older than the coarsest time a file system keeps, as the build stamp
//!   does), so an edit within the same tick cannot hide behind an unchanged time.
//! - A served file counts as read for the build stamp ([`vpm::probe::note_read`]), with the size,
//!   time and hash it was stored with.
//! - The file holds an index first, then the sources and parses, each checked by a CRC-32 when
//!   read; a load reads the index and the entries it uses, nothing else. A file written by
//!   another compiler (its identity is in the header) or that fails its check counts as empty.
//! - It grows with what loads read (a `velt check --std` adds all of std) and is rewritten whole,
//!   to a temporary file renamed over it, by a load that read a file it lacked or that changed.
//!   One file per std root: a rebuilt compiler overwrites it.
//! - Off with the build cache (no [`crate::StdAstCache`]), and never for the language server's
//!   unsaved buffers (the loader asks it only for files read from disk).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Component, Path, PathBuf};

use velt_build_cache::{Key, KeyHasher};
use velt_common::FileId;
use velt_syntax::ast;

use crate::paths::FileKeys;
use crate::std_ast::NO_FILE;
use crate::{LoadOptions, Loader, StdAstCache};

#[cfg(test)]
#[path = "std_snapshot_tests.rs"]
mod tests;

/// The cache's kind for the snapshot's own directory.
const KIND: &str = "std-snapshot";
const MAGIC: &[u8; 8] = b"VELTSNP1";

/// One file of the snapshot.
#[derive(Clone)]
struct Entry {
    size: u64,
    time: u128,
    hash: String,
    plain_key: bool,
    data: Data,
}

/// Where an entry's source and parse are: in the snapshot file (offset, lengths, CRC-32 of both),
/// or in memory (added by this load).
#[derive(Clone)]
enum Data {
    InFile {
        at: u64,
        src: u32,
        ast: u32,
        crc: u32,
    },
    Added {
        src: String,
        ast: Vec<u8>,
    },
}

/// A load's view of the snapshot of std root [`StdSnapshot::root`].
pub(crate) struct StdSnapshot {
    /// The std root as the load spells it, and its real path.
    root: PathBuf,
    real_root: PathBuf,
    /// The snapshot file, and the file opened for reading (`None`: no snapshot yet).
    path: PathBuf,
    file: Option<File>,
    file_size: u64,
    compiler: Key,
    entries: HashMap<String, Entry>,
    /// Parses of files served and not yet taken ([`Self::take_parse`]), by path below the root.
    served: RefCell<HashMap<String, Vec<u8>>>,
    /// Size and time of files read from disk, as checked before the read, by path below the root.
    missed: RefCell<HashMap<String, (u64, u128)>>,
    /// Files served by this load (tests count them).
    hits: std::cell::Cell<u32>,
    dirty: bool,
}

impl StdSnapshot {
    /// The snapshot of std root `root` in `cache`'s directory (empty when there is none yet or
    /// it is unusable); `None` when the root has no real path.
    pub(crate) fn open(cache: StdAstCache<'_>, root: &Path) -> Option<StdSnapshot> {
        let real_root = std::fs::canonicalize(root).ok()?;
        let mut name = KeyHasher::new();
        name.part(real_root.as_os_str().as_encoded_bytes());
        let path = cache.cache.own_dir(KIND).join(name.finish().hex());
        let mut snap = StdSnapshot {
            root: root.to_path_buf(),
            real_root,
            path,
            file: None,
            file_size: 0,
            compiler: cache.compiler,
            entries: HashMap::new(),
            served: RefCell::default(),
            missed: RefCell::default(),
            hits: Default::default(),
            dirty: false,
        };
        if let Ok(file) = File::open(&snap.path) {
            if let Some(entries) = read_index(&file, &snap.compiler) {
                snap.entries = entries;
                snap.file_size = file.metadata().map_or(0, |m| m.len());
                snap.file = Some(file);
            }
        }
        Some(snap)
    }

    /// `path`'s path below the std root, when it is one written without `.` or `..`.
    fn rel(&self, path: &Path) -> Option<String> {
        let rest = path.strip_prefix(&self.root).ok()?;
        let mut out = String::new();
        for c in rest.components() {
            let Component::Normal(part) = c else {
                return None;
            };
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(part.to_str()?);
        }
        (!out.is_empty()).then_some(out)
    }

    /// The file keys ([`crate::paths::file_key`]) of the entries whose real path is the root's
    /// joined with theirs, by path as the load spells it.
    pub(crate) fn plain_keys(&self) -> impl Iterator<Item = (PathBuf, PathBuf)> + '_ {
        (self.entries.iter().filter(|(_, e)| e.plain_key))
            .map(|(rel, _)| (self.root.join(rel), self.real_root.join(rel)))
    }

    /// The text of std file `path` when the snapshot holds it as it is on disk (noted as read
    /// for the build stamp), its parse kept for [`Self::take_parse`]; `None` to read the disk.
    pub(crate) fn read(&self, path: &Path) -> Option<String> {
        let rel = self.rel(path)?;
        let now = vpm::probe::stat(path);
        let entry = self.entries.get(&rel);
        let hit = entry.filter(|e| now == Some((e.size, e.time)));
        // A file it lacks, that changed, or whose entry fails its check is read from disk and
        // stored again.
        let Some((entry, (src, ast))) = hit.and_then(|e| Some((e, self.data(e)?))) else {
            if let Some(now) = now {
                self.missed.borrow_mut().insert(rel, now);
            }
            return None;
        };
        vpm::probe::note_read(path, (entry.size, entry.time), entry.hash.clone());
        self.served.borrow_mut().insert(rel, ast);
        self.hits.set(self.hits.get() + 1);
        Some(src)
    }

    /// An entry's source and parse; `None` when they cannot be read or fail their check.
    fn data(&self, entry: &Entry) -> Option<(String, Vec<u8>)> {
        match &entry.data {
            Data::Added { src, ast } => Some((src.clone(), ast.clone())),
            &Data::InFile { at, src, ast, crc } => {
                let end = at.checked_add(u64::from(src) + u64::from(ast))?;
                if end > self.file_size {
                    return None;
                }
                let mut buf = vec![0u8; src as usize + ast as usize];
                read_at(self.file.as_ref()?, &mut buf, at).ok()?;
                if crc32fast::hash(&buf) != crc {
                    return None;
                }
                let ast = buf.split_off(src as usize);
                Some((String::from_utf8(buf).ok()?, ast))
            }
        }
    }

    /// The parse of std file `path` that [`Self::read`] served.
    pub(crate) fn take_parse(&self, path: &Path) -> Option<Vec<u8>> {
        self.served.borrow_mut().remove(&self.rel(path)?)
    }

    /// Keep std file `path`, read from disk as `src` and parsed as `ast` (encoded), when its time
    /// was settled before the read.
    pub(crate) fn add(&mut self, path: &Path, src: &str, ast: Vec<u8>) {
        let Some(rel) = self.rel(path) else {
            return;
        };
        let Some((size, time)) = self.missed.get_mut().remove(&rel) else {
            return;
        };
        if !vpm::probe::is_settled(time) || size != src.len() as u64 {
            return;
        }
        let plain_key = crate::paths::file_key(path) == self.real_root.join(&rel);
        let entry = Entry {
            size,
            time,
            hash: vpm::probe::content_hash(src.as_bytes()),
            plain_key,
            data: Data::Added {
                src: src.to_string(),
                ast,
            },
        };
        self.entries.insert(rel, entry);
        self.dirty = true;
    }

    /// Write the snapshot when this load added to it. Best effort: a snapshot that cannot be
    /// written is only a slower next load.
    pub(crate) fn save(&mut self, cache: StdAstCache<'_>) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let Ok(dir) = cache.cache.own_dir_for_write(KIND) else {
            return;
        };
        let mut items: Vec<(&String, &Entry)> = self.entries.iter().collect();
        items.sort_by(|a, b| a.0.cmp(b.0));
        let mut data: Vec<u8> = vec![];
        let mut index: Vec<u8> = vec![];
        let mut count = 0u32;
        for (rel, entry) in items {
            let Some((src, ast)) = self.data(entry) else {
                continue;
            };
            let at = data.len() as u64;
            let start = data.len();
            data.extend_from_slice(src.as_bytes());
            data.extend_from_slice(&ast);
            let crc = crc32fast::hash(&data[start..]);
            put_bytes(&mut index, rel.as_bytes());
            index.extend_from_slice(&entry.size.to_le_bytes());
            index.extend_from_slice(&entry.time.to_le_bytes());
            put_bytes(&mut index, entry.hash.as_bytes());
            index.push(entry.plain_key as u8);
            index.extend_from_slice(&at.to_le_bytes());
            index.extend_from_slice(&(src.len() as u32).to_le_bytes());
            index.extend_from_slice(&(ast.len() as u32).to_le_bytes());
            index.extend_from_slice(&crc.to_le_bytes());
            count += 1;
        }
        let mut out = Vec::with_capacity(64 + index.len() + data.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.compiler.0);
        put_bytes(&mut out, velt_syntax::AST_FORMAT);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(index.len() as u64).to_le_bytes());
        out.extend_from_slice(&crc32fast::hash(&index).to_le_bytes());
        out.extend_from_slice(&index);
        // The index's offsets count from here.
        out.extend_from_slice(&data);
        let tmp = dir.join(format!(".tmp-{}", std::process::id()));
        if std::fs::write(&tmp, &out).is_ok() && std::fs::rename(&tmp, &self.path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// The snapshot of a load with the build cache and a std root, its plain file keys given to
/// `keys`.
pub(crate) fn open_for(opts: &LoadOptions<'_>, keys: &FileKeys) -> Option<StdSnapshot> {
    let snap = StdSnapshot::open(opts.std_ast_cache?, opts.std_root.as_deref()?)?;
    for (path, key) in snap.plain_keys() {
        keys.insert(path, key);
    }
    Some(snap)
}

impl Loader<'_, '_> {
    /// Contents of `path`: the overlay's if it has the file, else the snapshot's if it holds the
    /// file as it is on disk, else the disk's.
    pub(crate) fn read(&self, path: &Path) -> std::io::Result<String> {
        // `file_key` costs a filesystem round trip (a few hundred µs on Windows).
        if !self.overlay.is_empty() {
            if let Some(src) = self.overlay.get(&self.keys.of(path)) {
                return Ok(src.clone());
            }
        }
        if let Some(src) = self.snapshot.as_ref().and_then(|s| s.read(path)) {
            return Ok(src);
        }
        vpm::probe::read_to_string(path)
    }

    /// The parse of std file `path` (file `file` of the source map; `on_disk`: not an editor's
    /// unsaved buffer): the snapshot's when it served the file, else a parse through the cache
    /// ([`crate::std_ast`]), kept in the snapshot.
    pub(crate) fn parse_std(
        &mut self,
        path: &Path,
        file: FileId,
        plain_ts: bool,
        on_disk: bool,
    ) -> ast::Module {
        let served = (self.snapshot.as_ref().filter(|_| on_disk)).and_then(|s| s.take_parse(path));
        if let Some(module) = served.and_then(|bytes| velt_syntax::decode_module(&bytes, file)) {
            return module;
        }
        let src = &self.sm.get(file).src;
        let (module, diags) = self.std_parser.parse(file, src, plain_ts, on_disk);
        if let Some(snap) = self
            .snapshot
            .as_mut()
            .filter(|_| on_disk && diags.is_empty())
        {
            // File 0's empty spans at 0 would be stored as `Span::DUMMY`: stored as parsed for
            // no file instead (as `std_ast` does).
            let bytes = match file {
                FileId(0) => {
                    let (m, _) = crate::std_ast::parse_source(NO_FILE, src, plain_ts);
                    velt_syntax::encode_module(&m, NO_FILE)
                }
                _ => velt_syntax::encode_module(&module, file),
            };
            snap.add(path, src, bytes);
        }
        self.diags.extend(diags);
        module
    }

    /// The parse of std file `path`, read as `src`, for a look whose spans nobody reads (a global
    /// module's names, [`crate::globals`]): the snapshot's when it served the file, else a parse
    /// through the cache, kept in the snapshot.
    pub(crate) fn parse_std_unplaced(&mut self, path: &Path, src: &str) -> ast::Module {
        let served = self.snapshot.as_ref().and_then(|s| s.take_parse(path));
        if let Some(module) = served.and_then(|bytes| velt_syntax::decode_module(&bytes, NO_FILE)) {
            return module;
        }
        let (module, diags) = self.std_parser.parse(NO_FILE, src, false, true);
        if let Some(snap) = self.snapshot.as_mut().filter(|_| diags.is_empty()) {
            snap.add(path, src, velt_syntax::encode_module(&module, NO_FILE));
        }
        module
    }

    /// Write the snapshot when the load added to it.
    pub(crate) fn save_snapshot(&mut self) {
        if let (Some(snap), Some(cache)) = (self.snapshot.as_mut(), self.opts.std_ast_cache) {
            snap.save(cache);
        }
    }
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// A little-endian reader over a byte slice.
struct Reader<'b> {
    bytes: &'b [u8],
}

impl<'b> Reader<'b> {
    fn take(&mut self, n: usize) -> Option<&'b [u8]> {
        if self.bytes.len() < n {
            return None;
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Some(head)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }
    fn bytes(&mut self) -> Option<&'b [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
}

/// The entries of snapshot file `file`, when it is one of compiler `compiler` and its index
/// passes its check. Offsets come out absolute.
fn read_index(file: &File, compiler: &Key) -> Option<HashMap<String, Entry>> {
    let size = file.metadata().ok()?.len();
    let mut head = vec![0u8; 8 + 32 + 4 + velt_syntax::AST_FORMAT.len() + 4 + 8 + 4];
    read_at(file, &mut head, 0).ok()?;
    let mut r = Reader { bytes: &head };
    if r.take(8)? != MAGIC || r.take(32)? != compiler.0 || r.bytes()? != velt_syntax::AST_FORMAT {
        return None;
    }
    let count = r.u32()?;
    let len = r.u64()?;
    let crc = r.u32()?;
    // The header has no check of its own: lengths beyond the file are a damaged one.
    if len > size.saturating_sub(head.len() as u64) {
        return None;
    }
    let mut index = vec![0u8; usize::try_from(len).ok()?];
    read_at(file, &mut index, head.len() as u64).ok()?;
    if crc32fast::hash(&index) != crc {
        return None;
    }
    let base = head.len() as u64 + len;
    let mut r = Reader { bytes: &index };
    let mut out = HashMap::with_capacity((count as usize).min(index.len() / 64));
    for _ in 0..count {
        let rel = std::str::from_utf8(r.bytes()?).ok()?.to_string();
        let size = r.u64()?;
        let time = r.u128()?;
        let hash = std::str::from_utf8(r.bytes()?).ok()?.to_string();
        let plain_key = r.take(1)?[0] == 1;
        let at = base + r.u64()?;
        let (src, ast, crc) = (r.u32()?, r.u32()?, r.u32()?);
        let data = Data::InFile { at, src, ast, crc };
        out.insert(
            rel,
            Entry {
                size,
                time,
                hash,
                plain_key,
                data,
            },
        );
    }
    // The count is in the header too: the index must hold exactly that many entries.
    r.bytes.is_empty().then_some(out)
}

/// Fill `buf` from `file` at offset `at`.
fn read_at(file: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_exact_at(file, buf, at)
    }
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < buf.len() {
            let n =
                std::os::windows::fs::FileExt::seek_read(file, &mut buf[done..], at + done as u64)?;
            if n == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            done += n;
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = file;
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(buf)
    }
}
