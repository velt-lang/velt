//! The build cache: compiled code shared by every build on the machine, whatever the project or
//! the compiler version, so nothing is compiled twice.
//!
//! - Entries are keyed by content: the key is a hash of everything the value depends on (the
//!   code, the target and settings, the version of whatever compiled it), so an entry is never
//!   stale, and two compiler versions (projects can pin different ones) keep their entries side
//!   by side instead of overwriting each other's.
//! - Layout: `<root>/v5/<kind>/`. Entries under [`LARGE`] bytes (most compiled functions) are
//!   packed into a few files per kind (`pack`); larger ones (objects) are a file each (`files`).
//!   File entries ([`Cache::put_file`], [`Cache::path_of`]) are plain files in `<kind>/files/`,
//!   handed out by path, for whoever must pass a file on (a linker): the cached std object.
//!   Writers in several processes at once are safe, and readers never see half an entry.
//! - Size: the cache stays under a limit (default [`DEFAULT_LIMIT`], `$VELT_BUILD_CACHE_SIZE`),
//!   counted as the disk space its files take (whole blocks). A hit marks its entry used (at
//!   most once per [`TOUCH_EVERY`]), and [`Cache::collect_garbage_if_due`], called when a build or
//!   check ends, removes the entries used least recently once the cache outgrows the limit, down
//!   to three quarters of it, and the directories of other layout versions. The processes sharing
//!   the cache count together what they store (`limit`). The limit holds between builds: one that
//!   runs may take the cache past it, and what it stored last is the last to go.
//! - Ownership: the root holds a [`MARKER`] (`CACHEDIR.TAG`, which backup tools skip) from the
//!   first write on. [`Cache::clear`] and garbage collection act only on a root that has it, and
//!   remove only what the cache made, by its contents (`form`), so a `$VELT_BUILD_CACHE` naming a directory with other
//!   files in it (or the home directory) loses none of them.
//! - Trust: entries are used as they are (as sccache does), so the directory must be writable
//!   only by users whose code may run in the builds.
//!
//! Nothing here can fail a build: an entry that cannot be read is a miss, and one that cannot be
//! written is just not cached.

mod files;
mod form;
mod hosts;
mod index;
mod limit;
mod pack;
pub mod versions;
mod warm;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

pub use files::Looked;
pub use hosts::{HOSTS, HOST_LOCK};
use pack::Packs;
use warm::WARM;
pub use warm::{
    hold_warm_out, hook_manifest, hooks_dir, hooks_swept, warm_marker, warm_out, Warmed,
};

/// The layout version: a change of the layout or of how keys are made starts a new directory
/// (garbage collection removes the others).
const LAYOUT: &str = "v5";
/// The file that marks a directory as a build cache (<https://bford.info/cachedir/>).
pub const MARKER: &str = "CACHEDIR.TAG";
const MARKER_TEXT: &str = "Signature: 8a477f597d28d172789f06886806bc55\n\
# This directory is Velt's build cache (velt clean --cache empties it).\n";
/// Entries of at least this many bytes are a file each; smaller ones are packed.
pub const LARGE: usize = 16 << 10;
/// Default size limit: 2 GiB.
pub const DEFAULT_LIMIT: u64 = 2 << 30;
/// A hit refreshes its entry's time of use when that is older than this.
pub const TOUCH_EVERY: Duration = Duration::from_secs(60 * 60);
/// A file entry whose path was handed out ([`Cache::path_of`]) this recently is not collected: the
/// build that asked may still have to link it.
pub const HANDED_OUT: Duration = Duration::from_secs(60 * 60);
/// How often [`Cache::collect_garbage_if_due`] looks at the cache's size.
const GC_EVERY: Duration = Duration::from_secs(60 * 60);
/// What `gc-stamp` holds; its time is the last collection's. Not empty: on Windows, writing
/// nothing over an empty file leaves its time as it was, and every later build collected.
const STAMP: &[u8] = b"collected
";
/// In a layout directory of a root that isn't the cache's alone: that was said ([`Cache::is_unkept`]).
const UNKEPT: &str = "unkept";
/// The most threads a batch's end writes its shards on ([`Cache::batch`]).
const FLUSH_THREADS: usize = 4;
/// Shards per thread below which another thread costs more than it saves.
const FLUSH_PER_THREAD: usize = 8;
/// Temporary files older than this are left over from a build that stopped while writing.
const STALE_TEMP: Duration = Duration::from_secs(60 * 60);

/// A key: the BLAKE3 hash of what an entry depends on (layouts before `v5` used SHA-256, which
/// cost about 8% of a warm build of a 10k-line program in hashing codegen units without SHA
/// instructions).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key(pub [u8; 32]);

impl Key {
    /// The key of `parts`, each length-prefixed (so `["ab", "c"]` and `["a", "bc"]` differ).
    pub fn of(parts: &[&[u8]]) -> Key {
        let mut h = KeyHasher::new();
        for p in parts {
            h.part(p);
        }
        h.finish()
    }

    /// Lowercase hex.
    pub fn hex(&self) -> String {
        hex(&self.0)
    }
}

/// Builds a [`Key`] from parts.
#[derive(Clone, Default)]
pub struct KeyHasher(blake3::Hasher);

impl KeyHasher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one part, length-prefixed.
    pub fn part(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.update(&(bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
        self
    }

    pub fn finish(self) -> Key {
        Key(*self.0.finalize().as_bytes())
    }
}

/// Entries and the disk space they take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Entries in the cache.
    pub entries: u64,
    /// Bytes its files take on disk.
    pub bytes: u64,
}

/// The cache under one root directory.
pub struct Cache {
    /// `<root>`.
    root: PathBuf,
    /// `<root>/v5`.
    dir: PathBuf,
    /// The size limit in bytes.
    limit: u64,
    /// Bytes this process stored.
    written: AtomicU64,
    /// What those take on disk, but for what the shared count has of them already (`limit`).
    grown: AtomicU64,
    /// The kinds whose own directory this process opened, with what that took on disk then: their
    /// users write there themselves.
    own: Mutex<HashMap<String, u64>>,
    /// The packed entries of each kind used so far.
    packs: Mutex<HashMap<String, Arc<Packs>>>,
    /// The root is velt's own place, not one a user named ([`Cache::at_home`]).
    home: bool,
    /// This process made sure the root has its marker.
    marked: std::sync::atomic::AtomicBool,
    /// How many [`Batch`]es are open: while any is, small entries are written when the last
    /// closes.
    batches: AtomicUsize,
}

/// An open batch of writes ([`Cache::batch`]): the last one dropped writes what they held.
#[must_use = "the batch ends when the guard is dropped"]
pub struct Batch<'a>(&'a Cache);

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        if self.0.batches.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.0.flush();
        }
    }
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache")
            .field("dir", &self.dir)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Cache {
    /// The cache under `root` (created on the first write), kept under `limit` bytes.
    pub fn new(root: &Path, limit: u64) -> Cache {
        Cache {
            root: root.to_path_buf(),
            dir: root.join(LAYOUT),
            limit,
            written: AtomicU64::new(0),
            grown: AtomicU64::new(0),
            own: Mutex::default(),
            packs: Mutex::default(),
            home: false,
            marked: Default::default(),
            batches: AtomicUsize::new(0),
        }
    }

    /// The cache at velt's own place (`$VELT_HOME/build-cache`): the path says that what is there
    /// is the cache's. At any other, a directory's contents have to (`form`).
    pub fn at_home(self) -> Cache {
        Cache { home: true, ..self }
    }

    /// Is `path`, called `name` in the root, the cache's to remove?
    fn is_ours(&self, path: &Path, name: &str) -> bool {
        // This layout's directory is where this cache writes.
        name == LAYOUT
            || match self.home {
                true => is_layout(name) || [WARM, HOSTS, MARKER].contains(&name),
                false => form::is_ours(path, name),
            }
    }

    /// Whether the root holds a cache that isn't kept under its limit, as there are files beside it
    /// that aren't the cache's: true once for each root, for a warning.
    pub fn is_unkept(&self) -> bool {
        let said = self.dir.join(UNKEPT);
        let first = !self.is_cache() && self.dir.is_dir() && !said.exists();
        first && fs::write(said, b"").is_ok()
    }

    /// The size limit in bytes.
    pub fn limit(&self) -> u64 {
        self.limit
    }

    /// The entry of `kind` under `key` (a raw key: hashed when not 32 bytes long).
    pub fn get(&self, kind: &str, key: &[u8]) -> Option<Vec<u8>> {
        self.get_key(kind, &raw_key(key))
    }

    /// The entry of `kind` under `key`, marking it used.
    pub fn get_key(&self, kind: &str, key: &Key) -> Option<Vec<u8>> {
        self.packs(kind)
            .get(key)
            .or_else(|| files::get(&self.large_dir(kind), key))
    }

    /// Store `value` as the entry of `kind` under `key` (a raw key: hashed when not 32 bytes).
    pub fn put(&self, kind: &str, key: &[u8], value: &[u8]) {
        self.put_key(kind, &raw_key(key), value);
    }

    /// Store `value` as `key`'s entry of `kind`; `false` if it could not be stored. During a
    /// [`Cache::batch`], a small entry is written when the batch ends (this process sees it at
    /// once).
    pub fn put_key(&self, kind: &str, key: &Key, value: &[u8]) -> bool {
        self.mark();
        let stored = if value.len() < LARGE {
            let defer = self.batches.load(Ordering::Acquire) > 0;
            let packs = self.packs(kind);
            let stored = packs.put(key, value, defer);
            // The last batch may have ended (and written its entries) since: written now.
            if defer && self.batches.load(Ordering::Acquire) == 0 {
                packs.flush();
            }
            stored.then_some((value.len() + pack::RECORD) as u64)
        } else {
            files::put(&self.large_dir(kind), key, value)
        };
        self.stored(value.len() as u64, stored)
    }

    /// What the host in `dir` (one of [`HOSTS`]) takes on disk, for [`Cache::host_built`].
    pub fn host_bytes(dir: &Path) -> u64 {
        files::disk_bytes(dir)
    }

    /// The host in `dir`, which took `before`, was built: what it takes more counts. Its builder
    /// writes there itself.
    pub fn host_built(&self, dir: &Path, before: u64) {
        let grown = Cache::host_bytes(dir).saturating_sub(before);
        self.grown.fetch_add(grown, Ordering::Relaxed);
    }

    /// Notes an entry of `len` bytes that took `grown` more on disk (`None`: it could not be
    /// stored); whether it was stored.
    fn stored(&self, len: u64, grown: Option<u64>) -> bool {
        if let Some(grown) = grown {
            self.written.fetch_add(len, Ordering::Relaxed);
            self.grown.fetch_add(grown, Ordering::Relaxed);
        }
        grown.is_some()
    }

    /// Store `value` as `key`'s entry of `kind` in place of the one there, for an entry that is
    /// not a pure function of its key (what a program's last build learned); `false` if it could
    /// not be stored. Other processes that already read the old entry may keep seeing it. Not
    /// atomic: the old value is dropped before the new one is written, so a failed write leaves
    /// no entry (a miss, as for a value that is being replaced because it is stale).
    pub fn replace_key(&self, kind: &str, key: &Key, value: &[u8]) -> bool {
        self.mark();
        let stored = if value.len() < LARGE {
            files::remove(&self.large_dir(kind), key);
            let stored = self.packs(kind).replace(key, value);
            stored.then_some((value.len() + pack::RECORD) as u64)
        } else {
            self.packs(kind).remove(key);
            files::replace(&self.large_dir(kind), key, value)
        };
        self.stored(value.len() as u64, stored)
    }

    /// Write the root's marker, once per process, before the first entry: into a new or empty
    /// root, or one holding only what the cache makes (a cache from before the marker). A root
    /// with other files is never adopted: entries are still stored there, but `clear` and garbage
    /// collection leave it alone.
    fn mark(&self) {
        if self.marked.swap(true, Ordering::Relaxed) {
            return;
        }
        // A new cache's count starts with it; one without a count is measured.
        if !self.dir.exists() {
            limit::start(&self.dir);
        }
        let marker = self.root.join(MARKER);
        if marker.exists() {
            return;
        }
        if self.home || form::is_only_ours(&self.root) {
            let _ = fs::create_dir_all(&self.root);
            let _ = fs::write(marker, MARKER_TEXT);
        }
    }

    /// Whether the root is a build cache (has its marker: cargo's target directory has one of the
    /// same name).
    pub fn is_cache(&self) -> bool {
        form::is_marker(&self.root.join(MARKER))
    }

    /// Bytes this process stored.
    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    /// Until the returned guard (and every other open one) is dropped, small entries stored are
    /// kept in memory, then written with one lock and two writes per shard: a build stores
    /// hundreds (each compiled function), and a write of each took a lock, three opens and two
    /// writes (a quarter of the codegen of a first build). Entries stored during a batch that
    /// a process never closes are not written (a miss next time, not an error).
    pub fn batch(&self) -> Batch<'_> {
        self.batches.fetch_add(1, Ordering::AcqRel);
        Batch(self)
    }

    /// Write what the batches held, of every kind: the shards on up to [`FLUSH_THREADS`]
    /// threads, as each is a lock, two opens and two writes of its own files (a first build's
    /// batch touches about a hundred shards, creating their files: 14 ms one after another).
    fn flush(&self) {
        let packs: Vec<Arc<Packs>> = (self.packs.lock().unwrap_or_else(PoisonError::into_inner))
            .values()
            .cloned()
            .collect();
        let shards: Vec<(&Packs, usize)> = (packs.iter())
            .flat_map(|p| p.pending().into_iter().map(move |n| (&**p, n)))
            .collect();
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some((p, n)) = shards.get(next.fetch_add(1, Ordering::Relaxed)) {
                p.flush_one(*n);
            }
        };
        let threads = FLUSH_THREADS.min(shards.len() / FLUSH_PER_THREAD);
        std::thread::scope(|s| {
            for _ in 1..threads {
                // A thread that cannot start leaves its share to the others.
                let _ = std::thread::Builder::new().spawn_scoped(s, work);
            }
            work();
        });
    }

    fn packs(&self, kind: &str) -> Arc<Packs> {
        let mut packs = self.packs.lock().unwrap_or_else(PoisonError::into_inner);
        let packs = packs
            .entry(kind.to_string())
            .or_insert_with(|| Arc::new(Packs::new(self.dir.join(kind))));
        Arc::clone(packs)
    }

    fn large_dir(&self, kind: &str) -> PathBuf {
        self.dir.join(kind).join("large")
    }

    fn files_dir(&self, kind: &str) -> PathBuf {
        self.dir.join(kind).join("files")
    }

    /// Store the file at `src` as `key`'s file entry of `kind`: a copy kept as a plain file, so
    /// that [`Self::path_of`] can hand its path to a linker. `false` if it could not be stored.
    pub fn put_file(&self, kind: &str, key: &Key, src: &Path) -> bool {
        self.mark();
        let stored = files::put_file(&self.files_dir(kind), key, src);
        self.stored(fs::metadata(src).map_or(0, |m| m.len()), stored)
    }

    /// The directory of `kind`'s own files: files their user keeps itself (one it rewrites
    /// whole and reads in parts, std's snapshot), under the cache's layout, so `clear` removes
    /// them with the rest. Garbage collection counts them and removes one as it does an entry, by
    /// its modification time ([`Self::used_own`]; there is one for each std a machine has had, so for each checkout of
    /// it). Not created: [`Self::own_dir_for_write`] does that.
    pub fn own_dir(&self, kind: &str) -> PathBuf {
        let dir = self.own_path(kind);
        let mut own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        if !own.contains_key(kind) {
            own.insert(kind.to_string(), files::disk_bytes(&dir));
        }
        dir
    }

    /// Mark `path`, one of a kind's own files, used now (at most once per [`TOUCH_EVERY`]): its user
    /// calls it when it reads the file, or a collection takes one in daily use for an old one.
    pub fn used_own(&self, path: &Path) {
        if let Ok(meta) = fs::metadata(path) {
            files::touch_if_old(path, &meta);
        }
    }

    fn own_path(&self, kind: &str) -> PathBuf {
        self.dir.join(kind).join("own")
    }

    /// What this process's kinds have written in their own directories since the last call.
    fn own_grown(&self) -> u64 {
        let mut own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        let grown = own.iter_mut().map(|(kind, before)| {
            let now = files::disk_bytes(&self.own_path(kind));
            now.saturating_sub(std::mem::replace(before, now))
        });
        grown.sum()
    }

    /// [`Self::own_dir`], created (and the root marked as a cache) for a write into it.
    pub fn own_dir_for_write(&self, kind: &str) -> std::io::Result<PathBuf> {
        self.mark();
        let dir = self.own_dir(kind);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Whether `kind` has held file entries in this cache: a build that can only read them need
    /// look for none when it has not.
    pub fn has_files(&self, kind: &str) -> bool {
        self.files_dir(kind).is_dir()
    }

    /// The path of `key`'s file entry of `kind`, once it passes its check (one that fails is
    /// removed), marking it used. The file stays for [`HANDED_OUT`] at least, then until garbage
    /// collection finds it unused for longest; a link that uses it for long should
    /// [`Self::touch`] it. Its size and time do
    /// not change while it is cached (the time of use is kept beside it), so a stamp that names
    /// it as an input stays valid.
    pub fn path_of(&self, kind: &str, key: &Key) -> Option<PathBuf> {
        files::path_of(&self.files_dir(kind), key)
    }

    /// What `key`'s file entry of `kind` is, for [`Self::paths_of`]: this reads it, and may be asked
    /// by several threads at once.
    pub fn look(&self, kind: &str, key: &Key) -> Looked {
        files::look(&self.files_dir(kind), key)
    }

    /// [`Self::path_of`] of each of `keys`, which [`Self::look`] gave `looked` for: a debug build asks
    /// for a thousand small objects.
    pub fn paths_of(&self, kind: &str, keys: &[Key], looked: Vec<Looked>) -> Vec<Option<PathBuf>> {
        files::hand_out(&self.files_dir(kind), keys, looked)
    }

    /// Remove `key`'s file entry of `kind` (one its user found unusable, so that the next store
    /// replaces it): whether there is none now. A file the OS keeps open stays, with its entry.
    pub fn remove_file(&self, kind: &str, key: &Key) -> bool {
        files::remove_file(&self.files_dir(kind), key)
    }

    /// Mark `key`'s file entry of `kind` used now.
    pub fn touch(&self, kind: &str, key: &Key) {
        files::touch(&self.files_dir(kind), key);
    }

    /// The files of `kind`'s large and file entries and its own (with sidecars and temporary files).
    fn entry_files(&self, kind: &str) -> Vec<PathBuf> {
        let mut all = files::files_under(&self.large_dir(kind));
        all.extend(files::files_under(&self.files_dir(kind)));
        all.extend(files::files_under(&self.own_path(kind)));
        all
    }

    /// The kinds on disk.
    fn kinds(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return vec![];
        };
        entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// [`Self::collect_garbage`] when this process stored anything and the cache is over its limit,
    /// as the processes sharing it count together, or the last collection was more than an hour
    /// ago. A collection another process has started is waited for, then looked at again. Where the
    /// count can't be kept, only the hourly look is left. A root that isn't marked as a cache is left
    /// alone, its count too: a collection there finds nothing, whatever the root holds.
    pub fn collect_garbage_if_due(&self) -> Option<(Usage, Usage)> {
        let grown = self.grown.swap(0, Ordering::Relaxed) + self.own_grown();
        if grown == 0 && self.written() == 0 {
            return None;
        }
        self.mark();
        if !self.is_cache() {
            return None;
        }
        let stamp = self.dir.join("gc-stamp");
        let collected = || fs::metadata(&stamp).and_then(|m| m.modified()).ok();
        if collected().is_none() {
            // The other layouts' directories go now, and the clock starts.
            self.remove_other_layouts();
            let _ = fs::write(&stamp, STAMP);
        }
        let due = |size: &Option<limit::Size>| {
            size.is_some_and(|size| size.is_over(self.limit))
                || collected().is_some_and(|t| t.elapsed().unwrap_or_default() > GC_EVERY)
        };
        let size = limit::add(&self.dir, grown);
        // A cache without a count is measured, once: by the process that could start one.
        let measure = size.is_none() && limit::start(&self.dir);
        if !measure && !due(&size) {
            return None;
        }
        let _collecting = limit::collecting(&self.dir);
        let size = limit::read(&self.dir);
        if !measure && !due(&size) {
            return None;
        }
        let _ = fs::write(&stamp, STAMP);
        let (before, after) = self.collect_garbage(self.limit);
        limit::settle(&self.dir, size, before.bytes, after.bytes);
        Some((before, after))
    }

    /// Remove other layout versions and leftover temporary files; then, if the cache takes more
    /// than `limit` bytes, the entries used least recently until it takes at most three quarters
    /// of it, but for the files handed out in the last hour ([`HANDED_OUT`]). Packs that hold much
    /// unreferenced data are rewritten. Returns the usage before and
    /// after.
    pub fn collect_garbage(&self, limit: u64) -> (Usage, Usage) {
        if !self.is_cache() {
            return (Usage::default(), Usage::default());
        }
        self.remove_other_layouts();
        let before = self.usage();
        // (time of last use in minutes, bytes) of every entry.
        let mut items: Vec<(u32, u64)> = Vec::new();
        let now = SystemTime::now();
        for kind in self.kinds() {
            // A shard rewrite that stopped (or whose rename failed) leaves its temporary files.
            for path in files::files_in(&self.dir.join(&kind)) {
                let old = fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| now.duration_since(t).unwrap_or_default() > STALE_TEMP);
                if files::is_temp(&path) && old {
                    let _ = fs::remove_file(&path);
                }
            }
            for (_, entries) in self.packs(&kind).scan() {
                let record = pack::RECORD as u64;
                let sizes = entries
                    .values()
                    .map(|e| (e.time, u64::from(e.len) + record));
                items.extend(sizes);
            }
            for path in self.entry_files(&kind) {
                let Ok(meta) = fs::metadata(&path) else {
                    continue;
                };
                let used = files::used(&path, &meta);
                if files::is_temp(&path) {
                    if now.duration_since(used).unwrap_or_default() > STALE_TEMP {
                        let _ = fs::remove_file(&path);
                    }
                    continue;
                }
                // A sidecar goes with its file (and counts as overhead).
                if !files::is_sidecar(&path) {
                    items.push((minutes(used), files::disk_size(&meta)));
                }
            }
        }
        let hosts = hosts::all(&self.root);
        items.extend(hosts.iter().map(|h| (minutes(h.used), h.bytes)));
        let mut cutoff = 0;
        if before.bytes > limit {
            // What the files take beyond their entries (partly used blocks, index files) stays
            // whatever is removed, so the entries must fit in the rest.
            let mut left: u64 = items.iter().map(|i| i.1).sum();
            let overhead = before.bytes.saturating_sub(left);
            let target = (limit / 4 * 3).saturating_sub(overhead);
            items.sort_unstable();
            for (time, size) in items {
                if left <= target {
                    break;
                }
                left = left.saturating_sub(size);
                cutoff = time + 1;
            }
        }
        for kind in self.kinds() {
            let packs = self.packs(&kind);
            for n in 0..pack::SHARDS {
                let _ = packs.compact(n, cutoff);
            }
            let handed_out = self.files_dir(&kind);
            for path in self.entry_files(&kind) {
                let used = fs::metadata(&path).map(|m| files::used(&path, &m));
                if files::is_sidecar(&path) || !used.is_ok_and(|t| minutes(t) < cutoff) {
                    continue;
                }
                match path.starts_with(&handed_out) {
                    true => files::collect_file(&handed_out, &path),
                    false => drop(fs::remove_file(&path)),
                }
            }
        }
        for host in hosts.iter().filter(|h| minutes(h.used) < cutoff) {
            hosts::collect(&host.dir);
        }
        #[cfg(test)]
        limit_tests::others_store();
        (before, self.usage())
    }

    /// Directories of other layout versions under the root (`v1`, ...).
    fn remove_other_layouts(&self) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let old = is_layout(&name) && name != LAYOUT;
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            if old && is_dir && self.is_ours(&e.path(), &name) {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }

    /// Entries and the disk space of the cache.
    pub fn usage(&self) -> Usage {
        let mut usage = Usage::default();
        for host in hosts::all(&self.root) {
            usage.entries += 1;
            usage.bytes += host.bytes;
        }
        for kind in self.kinds() {
            let packs = self.packs(&kind);
            usage.bytes += packs.disk_bytes();
            usage.entries += packs
                .scan()
                .iter()
                .map(|(_, e)| e.len() as u64)
                .sum::<u64>();
            for path in self.entry_files(&kind) {
                if files::is_temp(&path) {
                    continue;
                }
                if let Ok(meta) = fs::metadata(&path) {
                    usage.entries += u64::from(!files::is_sidecar(&path));
                    usage.bytes += files::disk_size(&meta);
                }
            }
        }
        usage
    }

    /// Remove every entry (all layout versions) and what else the cache made in its root, then
    /// the root if nothing else is left in it. Refuses a root without the cache's marker: it may
    /// be any directory (`$VELT_BUILD_CACHE`), and its files are not the cache's to delete.
    pub fn clear(&self) -> std::io::Result<()> {
        if !self.root.exists() {
            return Ok(());
        }
        if !self.is_cache() {
            return Err(std::io::Error::other(format!(
                "{} is not a build cache (it has no {MARKER}); not removing anything",
                self.root.display()
            )));
        }
        for e in fs::read_dir(&self.root)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !self.is_ours(&e.path(), &name) {
                continue;
            }
            match e.file_type()?.is_dir() {
                true => fs::remove_dir_all(e.path())?,
                false => fs::remove_file(e.path())?,
            }
        }
        let _ = fs::remove_dir(&self.root);
        self.packs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.marked.store(false, Ordering::Relaxed);
        Ok(())
    }
}

/// Whether `name` is a layout directory's (`v1`, `v2`, ...).
fn is_layout(name: &str) -> bool {
    name.len() > 1 && name.starts_with('v') && name[1..].bytes().all(|b| b.is_ascii_digit())
}

/// The check of an entry's value, read on every hit: its CRC-32, which tells a value written
/// whole from one torn or damaged (all the check is for; keys are BLAKE3 hashes) at a fraction of
/// the cost of a cryptographic hash. Layouts before `v4` checked the first 8 bytes of the value's
/// SHA-256. Never 0 for an empty value, whose CRC-32 is 0: a record or header a crash left zeroed
/// (length and check 0) matches no value.
fn checksum(value: &[u8]) -> u64 {
    match value {
        [] => 1,
        _ => u64::from(crc32fast::hash(value)),
    }
}

/// `key` as a [`Key`]: itself when it is 32 bytes (already a hash), else its hash.
fn raw_key(key: &[u8]) -> Key {
    match <[u8; 32]>::try_from(key) {
        Ok(k) => Key(k),
        Err(_) => Key::of(&[key]),
    }
}

/// Minutes since 1970.
fn minutes(t: SystemTime) -> u32 {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    (secs / 60) as u32
}

/// Lowercase hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[usize::from(b >> 4)] as char);
        s.push(DIGITS[usize::from(b & 15)] as char);
    }
    s
}

/// A size such as `500M`, `2G`, `1.5GB`, `0` or `1048576` (bytes) in bytes; `None` if it is not
/// one.
pub fn parse_size(text: &str) -> Option<u64> {
    let t = text.trim().to_ascii_uppercase();
    let t = t.strip_suffix('B').unwrap_or(&t);
    let (num, unit) = match t.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
        Some((i, _)) => (&t[..i], &t[i..]),
        None => (t, ""),
    };
    let scale: u64 = match unit {
        "" => 1,
        "K" | "KI" => 1 << 10,
        "M" | "MI" => 1 << 20,
        "G" | "GI" => 1 << 30,
        "T" | "TI" => 1 << 40,
        _ => return None,
    };
    let n: f64 = num.trim().parse().ok()?;
    (n.is_finite() && n >= 0.0).then_some((n * scale as f64) as u64)
}

#[cfg(test)]
mod limit_tests;
#[cfg(test)]
mod tests;
