//! std's snapshot: the std files a load reads, kept in one file of the build cache per std root,
//! so a load checks each file with one `stat` instead of opening, reading and resolving it, and
//! takes its parse from the snapshot too. On macOS and Windows, where opening a file and
//! resolving its real path cost ten or more times a `stat`, this is most of the time a `velt
//! check` of a small program spends loading.
//!
//! - An entry is a std file as a load read it: its path below the std root, its size and
//!   modification time then, the hash of its contents ([`vpm::probe::content_hash`], what a
//!   build stamp notes of a file read), its source, its parse ([`encode_parse`]: the function bodies a
//!   check decodes only when it reaches them apart from the rest), the parse's skeleton
//!   ([`crate::std_skeleton`], what a check that has std's unit on disk reads instead)
//!   and whether its real path is the std root's real path joined with that path (no link on the
//!   way, so the loader's file key needs no `realpath`).
//! - An entry is served only while the file has the size and time it had: an edited std file
//!   in a source checkout is read and parsed again, never served stale. Only files whose time is
//!   settled when they are read are stored (older than the coarsest time a file system keeps, as the build stamp
//!   does), so an edit within the same tick cannot hide behind an unchanged time.
//! - A served file counts as read for the build stamp ([`vpm::probe::note_read`]), with the size,
//!   time and hash it was stored with.
//! - The file holds an index first, then the sources and parses, each checked by a CRC-32 when
//!   read; a load reads the index and the entries it uses, nothing else. A file written by
//!   another compiler (its identity is in the header) or that fails its check counts as empty.
//! - It grows with what loads read (a `velt check --std` adds all of std) and is rewritten whole,
//!   to a temporary file renamed over it, when a build that read a file it lacked or that changed
//!   is done loading (the load's state, which every `load_more` of the check goes on from, is
//!   dropped): once per build.
//!   One file per std root: a rebuilt compiler overwrites it.
//! - A toolchain carries a snapshot of all of std (`<prefix>/lib/std-snapshot/std.snapshot`,
//!   written when it is packaged, `velt cache std-snapshot`), for its version: the version
//!   line alone, as an install may change the executable's time. A load takes from it the files
//!   the cache's snapshot lacks, each only while the file's bytes are the entry's source (an
//!   installed file's time is the installer's, so it says nothing), and the cache's snapshot
//!   then keeps those files as its own, checked by size and time from then on. It keeps them as
//!   entries that point at their source and parse in the toolchain's file, not as copies (a
//!   first build wrote 2.4 MB, 5.5 ms, for a JSON program), with that file's identity (its size
//!   and its index's CRC-32) in its header: against another toolchain snapshot (a reinstall, an
//!   upgrade) those entries are left out, and the files are taken from the toolchain's again.
//! - Off with the build cache (no [`crate::StdAstCache`]), and never for the language server's
//!   unsaved buffers (the loader asks it only for files read from disk).

use std::cell::RefCell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use velt_build_cache::{Key, KeyHasher};
use velt_common::FileId;
use velt_syntax::ast;

use crate::paths::FileKeys;
use crate::std_ast::NO_FILE;
use crate::std_skeleton::skeleton;
use crate::{LoadOptions, Loader, StdAstCache};
use velt_sema::lazy_bodies::{keep_lazy, LazyBodies};

/// The maps of entries by path below the std root: built and read at every load's start, so with
/// a fast hash (std's SipHash cost a warm `check` about 2M instructions).
type HashMap<K, V> = std::collections::HashMap<K, V, foldhash::fast::RandomState>;

/// A path separator: `/`, and `\` on Windows.
fn separator(b: u8) -> bool {
    b == b'/' || (cfg!(windows) && b == b'\\')
}

/// [`StdSnapshot::rel`] of `path` for the std root `root`.
pub(crate) fn rel_below(root: &Path, path: &Path) -> Option<String> {
    let root = root.as_os_str().as_encoded_bytes();
    let rest = path.as_os_str().as_encoded_bytes().strip_prefix(root)?;
    let rest = match rest.split_first() {
        Some((&b, after)) if separator(b) => after,
        _ if root.last().is_some_and(|&b| separator(b)) => rest,
        _ => return None,
    };
    let rest = std::str::from_utf8(rest).ok()?;
    let mut out = String::with_capacity(rest.len());
    for part in rest.split(|c: char| c.is_ascii() && separator(c as u8)) {
        if part.is_empty() || part == "." || part == ".." {
            return None;
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(part);
    }
    (!out.is_empty()).then_some(out)
}

#[path = "std_snapshot_index.rs"]
mod index;
#[cfg(test)]
#[path = "std_snapshot_tests.rs"]
mod tests;
#[path = "std_snapshot_unchanged.rs"]
mod unchanged;

#[path = "std_snapshot_deferred.rs"]
mod deferred;

use index::{open_index, put_bytes, ShippedId, Source};

/// The cache's kind for the snapshot's own directory.
const KIND: &str = "std-snapshot";
/// A toolchain's snapshot of all of std, beside its std root (`<prefix>/std`), written when it
/// is packaged ([`write_shipped`]) for the compiler's version ([`StdAstCache::version`]).
const SHIPPED: &str = "lib/std-snapshot/std.snapshot";
const MAGIC: &[u8; 8] = b"VELTSNP4";

/// One file of the snapshot.
#[derive(Clone)]
struct Entry {
    size: u64,
    time: u128,
    hash: String,
    plain_key: bool,
    /// From the toolchain's snapshot ([`SHIPPED`]): served only while the file's bytes are the
    /// entry's source, whatever its time, and never written into the cache's snapshot as it is.
    shipped: bool,
    data: Data,
}

/// Where an entry's skeleton ([`skeleton`], encoded), source and parse are: in a snapshot file,
/// one after the other (offset, lengths, the CRC-32 of the skeleton and source and that of the
/// source and parse, since a load reads one pair or the other, [`Part`]; `shipped_file`: the
/// toolchain's, else the cache's), or in memory (added by this load).
#[derive(Clone)]
enum Data {
    InFile {
        at: u64,
        skel: u32,
        src: u32,
        ast: u32,
        skel_crc: u32,
        crc: u32,
        shipped_file: bool,
    },
    Added {
        skel: Vec<u8>,
        src: String,
        ast: Vec<u8>,
    },
}

impl Data {
    /// Source `src`, parsed as `module` in file `file`.
    fn added(src: String, module: &ast::Module, file: FileId) -> Data {
        Data::Added {
            skel: velt_syntax::encode_module(&skeleton(module), file),
            ast: encode_parse(module, file),
            src,
        }
    }
}

/// A std file's parse as an entry keeps it: the function bodies nothing before the type check
/// reads ([`keep_lazy`]), each encoded on its own, then the module without them. A check takes
/// those bodies as they are and decodes the ones it reaches.
fn encode_parse(module: &ast::Module, file: FileId) -> Vec<u8> {
    let mut module = module.clone();
    let mut out = keep_lazy(&mut module, file).to_bytes();
    out.extend_from_slice(&velt_syntax::encode_module(&module, file));
    out
}

/// The module [`encode_parse`] encoded, with its spans in `file`, and its bodies kept apart.
fn decode_parse(bytes: Vec<u8>, file: FileId) -> Option<(ast::Module, LazyBodies)> {
    let (bodies, bytes, at) = LazyBodies::from_bytes(bytes)?;
    let module = velt_syntax::decode_module(&bytes[at..], file)?;
    Some((module, bodies))
}

/// What of an entry is read with its source: its parse, or its skeleton.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Parse,
    Skeleton,
}

/// A shipped entry a load served ([`StdSnapshot::confirmed`]): the file's size and time, and
/// whether its key is plain once the load resolved it.
type Confirmed = ((u64, u128), Option<bool>);

/// A load's view of the snapshot of std root [`StdSnapshot::root`].
pub(crate) struct StdSnapshot {
    /// The std root as the load spells it, and its real path.
    root: PathBuf,
    real_root: PathBuf,
    /// The snapshot file, and the file opened for reading (`None`: no snapshot yet).
    path: PathBuf,
    file: Option<Arc<File>>,
    file_size: u64,
    compiler: Key,
    entries: HashMap<String, Entry>,
    /// What a file served gives as its parse: its skeleton with [`LoadOptions::std_skeletons`].
    part: Part,
    /// Parses of files served and not yet taken ([`Self::take_parse`]), by path below the root.
    served: RefCell<HashMap<String, Vec<u8>>>,
    /// Size and time of files read from disk, as checked before the read, by path below the root:
    /// those whose time was settled then ([`Self::add`]).
    missed: RefCell<HashMap<String, (u64, u128)>>,
    /// Shipped entries served by this load, with the size and time the file had before its bytes
    /// were compared (settled then), kept by [`Self::save`] as the cache's own, and whether the file's key is plain when the load
    /// resolved it ([`Self::note_key`]).
    confirmed: RefCell<HashMap<String, Confirmed>>,
    /// Installed files matched by content while making the unit key. Only the ones
    /// actually used for stubs go into `confirmed` and so into the cache.
    hashed: RefCell<HashMap<String, (u64, u128)>>,
    /// The toolchain's snapshot file and its size, when it has one for this compiler.
    shipped: Option<(Arc<File>, u64)>,
    /// What says which toolchain snapshot that is ([`ShippedId`]): the cache's entries that
    /// point into one are served only from that one.
    shipped_id: ShippedId,
    /// Paths below the root of the files served by this load, whose entries' hashes are their
    /// contents' ([`Self::served_hash`]).
    served_paths: RefCell<std::collections::HashSet<String>>,
    /// Files served by this load (tests count them).
    hits: std::cell::Cell<u32>,
    /// Toolchain entries this load compared with the file's bytes (tests count them).
    by_bytes: std::cell::Cell<u32>,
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
            entries: HashMap::default(),
            part: Part::Parse,
            served: RefCell::default(),
            missed: RefCell::default(),
            confirmed: RefCell::default(),
            hashed: RefCell::default(),
            shipped: None,
            shipped_id: ShippedId::NONE,
            served_paths: Default::default(),
            hits: Default::default(),
            by_bytes: Default::default(),
            dirty: false,
        };
        // The toolchain's first: the cache's entries that point into it are kept only if it is
        // the one they were written against.
        let shipped = (snap.real_root.parent()).map(|prefix| prefix.join(SHIPPED));
        let shipped = shipped.and_then(|path| open_index(&path, &cache.version, Source::Shipped));
        if let Some((_, _, id, _)) = &shipped {
            snap.shipped_id = *id;
        }
        let own = Source::Cache(snap.shipped_id);
        if let Some((file, size, _, entries)) = open_index(&snap.path, &cache.compiler, own) {
            cache.cache.used_own(&snap.path);
            snap.entries = entries;
            (snap.file, snap.file_size) = (Some(Arc::new(file)), size);
        } else {
            // A load with no snapshot of its own makes one ([`Self::save`], when dropped, with no
            // cache at hand): its directory now, in a root marked as a cache.
            let _ = cache.cache.own_dir_for_write(KIND);
        }
        // The toolchain's entries, for the files the cache's own lacks.
        if let Some((file, size, _, entries)) = shipped {
            for (rel, entry) in entries {
                snap.entries.entry(rel).or_insert(entry);
            }
            snap.shipped = Some((Arc::new(file), size));
        }
        Some(snap)
    }

    /// Serve files' skeletons as their parses, or their parses ([`LoadOptions::std_skeletons`]).
    pub(crate) fn set_skeletons(&mut self, on: bool) {
        self.part = if on { Part::Skeleton } else { Part::Parse };
    }

    /// `path`'s path below the std root (`/`-separated), when it is the root as the load spells
    /// it followed by names, none `.` or `..` or empty. Read off the bytes: a load asks it of
    /// every std file several times, and `Path::strip_prefix` and `components` walked each path
    /// (another spelling of the same file is read from disk, as a file the snapshot lacks).
    fn rel(&self, path: &Path) -> Option<String> {
        rel_below(&self.root, path)
    }

    /// The text of std file `path` when the snapshot holds it as it is on disk (noted as read
    /// for the build stamp), its parse kept for [`Self::take_parse`]; `None` to read the disk.
    pub(crate) fn read(&self, path: &Path) -> Option<String> {
        let (rel, src, ast) = self.serve(path, self.part)?;
        self.served.borrow_mut().insert(rel, ast);
        Some(src)
    }

    /// [`Self::read`] without the file's parse.
    pub(crate) fn read_unparsed(&self, path: &Path) -> Option<String> {
        let (_, src, _) = self.serve(path, Part::Skeleton)?;
        Some(src)
    }

    /// Serve std file `path`: its path below the root, its source and its `part`, encoded.
    fn serve(&self, path: &Path, part: Part) -> Option<(String, String, Vec<u8>)> {
        let rel = self.rel(path)?;
        let now = vpm::steady::stat(path);
        // Before its bytes are looked at: a time that settles only later (by the build's end)
        // says nothing of what was read, as a write in the same tick may have followed.
        let settled = now.filter(|&(_, time)| vpm::probe::is_settled(time));
        let entry = self.entries.get(&rel);
        // A shipped entry, by the file's bytes (an installed file's time is the installer's);
        // the cache's own, by size and time.
        let hit = match entry {
            Some(e) if e.shipped => now.and_then(|now| {
                self.by_bytes.set(self.by_bytes.get() + 1);
                let (src, ast) = self.data(e, part)?;
                let bytes = std::fs::read(path).ok()?;
                (bytes == src.as_bytes() && now.0 == bytes.len() as u64).then_some((src, ast))
            }),
            Some(e) => (now == Some((e.size, e.time)))
                .then(|| self.data(e, part))
                .flatten(),
            None => None,
        };
        // A file it lacks, that changed, or whose entry fails its check is read from disk and
        // stored again.
        let (Some(entry), Some((src, ast))) = (entry, hit) else {
            if let Some(now) = settled {
                self.missed.borrow_mut().insert(rel, now);
            }
            return None;
        };
        if let Some(stat) = settled.filter(|_| entry.shipped) {
            self.confirmed
                .borrow_mut()
                .insert(rel.clone(), (stat, None));
        }
        vpm::probe::note_read(path, settled, entry.hash.clone());
        self.served_paths.borrow_mut().insert(rel.clone());
        self.hits.set(self.hits.get() + 1);
        Some((rel, src, ast))
    }

    /// The hash of std file `path`'s contents ([`vpm::probe::content_hash`]) when this load served
    /// it ([`Self::read`]): the entry's, which the file's bytes then are.
    pub(crate) fn served_hash(&self, path: &Path) -> Option<String> {
        let rel = self.rel(path)?;
        if !self.served_paths.borrow().contains(&rel) {
            return None;
        }
        self.entries.get(&rel).map(|e| e.hash.clone())
    }

    /// Note the file key (`key()`, [`crate::paths::FileKeys::of`]) of std file `path` when it
    /// was served from the toolchain's snapshot: the load resolves it anyway, and [`Self::save`]
    /// needs to know whether it is plain.
    pub(crate) fn note_key(&self, path: &Path, key: impl FnOnce() -> PathBuf) {
        let Some(rel) = self.rel(path) else {
            return;
        };
        if let Some((_, plain)) = self.confirmed.borrow_mut().get_mut(&rel) {
            if plain.is_none() {
                *plain = Some(key() == self.real_root.join(&rel));
            }
        }
    }

    /// An entry's source and its `part`, encoded; `None` when they cannot be read or fail their
    /// check.
    fn data(&self, entry: &Entry, part: Part) -> Option<(String, Vec<u8>)> {
        match &entry.data {
            Data::Added { src, skel, ast } => {
                let bytes = if part == Part::Parse { ast } else { skel };
                Some((src.clone(), bytes.clone()))
            }
            &Data::InFile {
                at,
                skel,
                src,
                ast,
                skel_crc,
                crc,
                shipped_file,
            } => {
                let (file, file_size) = self.file_of(shipped_file)?;
                // The skeleton and the source, or the source and the parse.
                let pair = match part {
                    Part::Skeleton => (at, skel, src, skel_crc),
                    Part::Parse => (at.checked_add(u64::from(skel))?, src, ast, crc),
                };
                let (head, rest) = deferred::read_pair(file, file_size, pair)?;
                let (src, bytes) = match part {
                    Part::Skeleton => (rest, head),
                    Part::Parse => (head, rest),
                };
                Some((String::from_utf8(src).ok()?, bytes))
            }
        }
    }

    /// The parse of std file `path` that [`Self::read`] served.
    pub(crate) fn take_parse(&self, path: &Path) -> Option<Vec<u8>> {
        self.served.borrow_mut().remove(&self.rel(path)?)
    }

    /// Keep std file `path`, read from disk as `src` and parsed as `module` in file `file`, when
    /// its time was settled before the read ([`Self::read`]).
    pub(crate) fn add(&mut self, path: &Path, src: &str, module: &ast::Module, file: FileId) {
        let Some(rel) = self.rel(path) else {
            return;
        };
        let Some((size, time)) = self.missed.get_mut().remove(&rel) else {
            return;
        };
        if size != src.len() as u64 {
            return;
        }
        let plain_key = crate::paths::file_key(path) == self.real_root.join(&rel);
        let entry = Entry {
            size,
            time,
            hash: vpm::probe::content_hash(src.as_bytes()),
            plain_key,
            shipped: false,
            data: Data::added(src.to_string(), module, file),
        };
        self.entries.insert(rel, entry);
        self.dirty = true;
    }

    /// Write the snapshot when the loads that used it added to it: when it is dropped, once per
    /// build (each `load_more` of a check rewrote the whole file, 11 times in a first JSON
    /// build). Best effort: a snapshot that cannot be written is only a slower next load.
    pub(crate) fn save(&mut self) {
        // Shipped entries this load served become the cache's own, with the size and time the
        // file had when it was compared with them.
        for (rel, ((size, time), plain)) in std::mem::take(self.confirmed.get_mut()) {
            let Some(entry) = self.entries.get(&rel) else {
                continue;
            };
            // As the load resolved it (the realpath of each file again took 4 ms of a first
            // JSON build's end), else resolved now.
            let plain_key = plain.unwrap_or_else(|| {
                crate::paths::file_key(&self.root.join(&rel)) == self.real_root.join(&rel)
            });
            // Its source and parse stay where they are: the cache's file points at them.
            let entry = Entry {
                size,
                time,
                hash: entry.hash.clone(),
                plain_key,
                shipped: false,
                data: entry.data.clone(),
            };
            self.entries.insert(rel, entry);
            self.dirty = true;
        }
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let Some(dir) = self.path.parent() else {
            return;
        };
        let out = self.render(&self.compiler);
        let tmp = dir.join(format!(".tmp-{}", std::process::id()));
        if std::fs::write(&tmp, &out).is_ok() && std::fs::rename(&tmp, &self.path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// The snapshot file of the entries that are not shipped, for compiler `compiler`.
    fn render(&self, compiler: &Key) -> Vec<u8> {
        let mut items: Vec<(&String, &Entry)> =
            self.entries.iter().filter(|(_, e)| !e.shipped).collect();
        items.sort_by(|a, b| a.0.cmp(b.0));
        let mut data: Vec<u8> = vec![];
        let mut index: Vec<u8> = vec![];
        let mut count = 0u32;
        for (rel, entry) in items {
            let (shipped_file, at, lens, crcs) = match entry.data {
                // In the toolchain's file: pointed at, not copied (its offset is absolute).
                Data::InFile {
                    at,
                    skel,
                    src,
                    ast,
                    skel_crc,
                    crc,
                    shipped_file: true,
                } => (true, at, [skel, src, ast], [skel_crc, crc]),
                _ => {
                    let parsed = self.data(entry, Part::Parse);
                    let (Some((src, ast)), Some((_, skel))) =
                        (parsed, self.data(entry, Part::Skeleton))
                    else {
                        continue;
                    };
                    let at = data.len();
                    data.extend_from_slice(&skel);
                    data.extend_from_slice(src.as_bytes());
                    data.extend_from_slice(&ast);
                    let (from_src, from_ast) = (skel.len(), skel.len() + src.len());
                    let crcs = [&data[at..at + from_ast], &data[at + from_src..]];
                    let lens = [skel.len(), src.len(), ast.len()].map(|n| n as u32);
                    (false, at as u64, lens, crcs.map(crc32fast::hash))
                }
            };
            put_bytes(&mut index, rel.as_bytes());
            index.extend_from_slice(&entry.size.to_le_bytes());
            index.extend_from_slice(&entry.time.to_le_bytes());
            put_bytes(&mut index, entry.hash.as_bytes());
            index.push(entry.plain_key as u8);
            index.push(shipped_file as u8);
            index.extend_from_slice(&at.to_le_bytes());
            for n in lens.into_iter().chain(crcs) {
                index.extend_from_slice(&n.to_le_bytes());
            }
            count += 1;
        }
        let mut out = Vec::with_capacity(64 + index.len() + data.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&compiler.0);
        put_bytes(&mut out, velt_syntax::AST_FORMAT);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(index.len() as u64).to_le_bytes());
        out.extend_from_slice(&crc32fast::hash(&index).to_le_bytes());
        // The toolchain's snapshot this one's pointing entries are into.
        out.extend_from_slice(&self.shipped_id.size.to_le_bytes());
        out.extend_from_slice(&self.shipped_id.crc.to_le_bytes());
        out.extend_from_slice(&index);
        // The index's offsets count from here.
        out.extend_from_slice(&data);
        out
    }
}

/// `velt cache std-snapshot`: write the snapshot of every std file under `std_root` (test files
/// left out, as a toolchain leaves them out) for compiler version `version` to
/// `<out_dir>/std.snapshot`, `<out_dir>` being a toolchain's `lib/std-snapshot`, where a load
/// over its `std` finds it ([`SHIPPED`]). Returns how many files it holds; a file that does not parse is left
/// out (it is read from disk, as without a snapshot).
pub fn write_shipped(std_root: &Path, version: Key, out_dir: &Path) -> Result<usize, String> {
    let said = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let mut entries = HashMap::default();
    let mut pending = vec![std_root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for item in std::fs::read_dir(&dir)
            .map_err(|e| said(&dir, e))?
            .flatten()
        {
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if !name.ends_with(".velt") || name.ends_with(".test.velt") {
                continue;
            }
            let src = std::fs::read_to_string(&path).map_err(|e| said(&path, e))?;
            let (module, diags) = crate::std_ast::parse_source(NO_FILE, &src, false);
            let Some(rel) = path
                .strip_prefix(std_root)
                .ok()
                .filter(|_| diags.is_empty())
            else {
                continue;
            };
            let parts: Vec<String> = (rel.components())
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let entry = Entry {
                size: src.len() as u64,
                time: 0,
                hash: vpm::probe::content_hash(src.as_bytes()),
                plain_key: false,
                shipped: false,
                data: Data::added(src, &module, NO_FILE),
            };
            entries.insert(parts.join("/"), entry);
        }
    }
    let count = entries.len();
    let snap = StdSnapshot {
        root: std_root.to_path_buf(),
        real_root: std_root.to_path_buf(),
        path: PathBuf::new(),
        file: None,
        file_size: 0,
        compiler: version,
        entries,
        part: Part::Parse,
        served: RefCell::default(),
        missed: RefCell::default(),
        confirmed: RefCell::default(),
        hashed: RefCell::default(),
        shipped: None,
        shipped_id: ShippedId::NONE,
        served_paths: Default::default(),
        hits: Default::default(),
        by_bytes: Default::default(),
        dirty: false,
    };
    std::fs::create_dir_all(out_dir).map_err(|e| said(out_dir, e))?;
    let path = out_dir.join("std.snapshot");
    std::fs::write(&path, snap.render(&version)).map_err(|e| said(&path, e))?;
    Ok(count)
}

/// The snapshot of a load with the build cache and a std root, its plain file keys given to
/// `keys`.
pub(crate) fn open_for(opts: &LoadOptions<'_>, keys: &mut FileKeys) -> Option<StdSnapshot> {
    let mut snap = StdSnapshot::open(opts.std_ast_cache?, opts.std_root.as_deref()?)?;
    snap.set_skeletons(opts.std_skeletons);
    // The entries whose real path is the root's joined with theirs.
    let plain = (snap.entries.iter()).filter(|(_, e)| e.plain_key);
    keys.plain_std(
        &snap.root,
        &snap.real_root,
        plain.map(|(rel, _)| rel.as_str()),
    );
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
        if let Some(snapshot) = &self.snapshot {
            if let Some(src) = snapshot.read(path) {
                // The load takes the file's key next ([`FileKeys::of`] keeps it).
                snapshot.note_key(path, || self.keys.of(path));
                return Ok(src);
            }
        }
        vpm::probe::read_to_string(path)
    }

    /// The parse of std file `path` (file `file` of the source map; `on_disk`: not an editor's
    /// unsaved buffer): the snapshot's when it served the file, else a parse through the cache
    /// ([`crate::std_ast`]), kept in the snapshot. With the function bodies the check decodes when
    /// it reaches them apart ([`keep_lazy`]), unless the load wants them whole.
    pub(crate) fn parse_std(
        &mut self,
        path: &Path,
        file: FileId,
        plain_ts: bool,
        on_disk: bool,
    ) -> (ast::Module, LazyBodies) {
        let lazy = !self.opts.full_std_bodies && crate::lazy_std_bodies();
        let served = (self.snapshot.as_ref().filter(|_| on_disk)).and_then(|s| s.take_parse(path));
        let skeletons = self.opts.std_skeletons;
        let decoded = served.and_then(|bytes| match skeletons {
            true => Some((
                velt_syntax::decode_module(&bytes, file)?,
                Default::default(),
            )),
            false => decode_parse(bytes, file),
        });
        match decoded {
            Some((mut module, bodies)) if !lazy => {
                bodies.put_back(&mut module, file);
                return (module, Default::default());
            }
            Some(both) => return both,
            None => {}
        }
        let src = self.sm.get(file).text();
        let (mut module, diags) = self.std_parser.parse(file, src, plain_ts, on_disk);
        if let Some(snap) = self
            .snapshot
            .as_mut()
            .filter(|_| on_disk && diags.is_empty())
        {
            // File 0's empty spans at 0 would be stored as `Span::DUMMY`: stored as parsed for
            // no file instead (as `std_ast` does).
            match file {
                FileId(0) => {
                    let (m, _) = crate::std_ast::parse_source(NO_FILE, src, plain_ts);
                    snap.add(path, src, &m, NO_FILE);
                }
                _ => snap.add(path, src, &module, file),
            }
        }
        self.diags.extend(diags);
        let bodies = match lazy {
            true => keep_lazy(&mut module, file),
            false => Default::default(),
        };
        (module, bodies)
    }

    /// The parse of std file `path`, read as `src`, for a look whose spans nobody reads (a global
    /// module's names, [`crate::globals`]): the snapshot's when it served the file (the bodies it
    /// keeps apart left empty), else a parse through the cache, kept in the snapshot.
    pub(crate) fn parse_std_unplaced(&mut self, path: &Path, src: &str) -> ast::Module {
        let served = self.snapshot.as_ref().and_then(|s| s.take_parse(path));
        let decoded = served.and_then(|bytes| match self.opts.std_skeletons {
            true => velt_syntax::decode_module(&bytes, NO_FILE),
            false => Some(decode_parse(bytes, NO_FILE)?.0),
        });
        if let Some(module) = decoded {
            return module;
        }
        let (module, diags) = self.std_parser.parse(NO_FILE, src, false, true);
        if let Some(snap) = self.snapshot.as_mut().filter(|_| diags.is_empty()) {
            snap.add(path, src, &module, NO_FILE);
        }
        module
    }
}

/// A load's snapshot travels in its [`crate::LoadState`] through every `load_more` of the check
/// and is dropped with it, once the build is done with loading: written then.
impl Drop for StdSnapshot {
    fn drop(&mut self) {
        self.save();
    }
}
