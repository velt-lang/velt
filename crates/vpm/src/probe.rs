//! What module resolution looked at: while [`record`] runs a function, the file system calls
//! that the module loader and the npm resolver make through this module ([`is_file`],
//! [`is_dir`], [`read_dir`], [`read_to_string`], [`canonicalize`]) are noted in a [`Seen`], so a build can tell
//! later whether anything that decided how its imports resolved has changed (the compiler's
//! build stamp, #1612): a path probed is a file, a directory or missing as it was, a directory
//! lists the same entries, a file read has the same contents, a link leads where it led.
//!
//! Outside [`record`] the calls only do what `std` does. Notes are per thread: resolution runs
//! on the thread that loads the program. The content hashes they carry are also kept for the
//! process ([`noted_hash`]), for code on other threads that would hash the same files again.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a path was when it was probed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// Something else (a device, a socket).
    Other,
    Missing,
}

impl Kind {
    /// What `path` is now (symbolic links followed, as `Path::is_file` does).
    pub fn of(path: &Path) -> Kind {
        Self::of_metadata(std::fs::metadata(path).ok().as_ref())
    }

    pub(crate) fn of_metadata(meta: Option<&std::fs::Metadata>) -> Kind {
        match meta {
            Some(m) if m.is_file() => Kind::File,
            Some(m) if m.is_dir() => Kind::Dir,
            Some(_) => Kind::Other,
            None => Kind::Missing,
        }
    }

    /// One letter, for text formats.
    pub fn letter(self) -> char {
        match self {
            Kind::File => 'f',
            Kind::Dir => 'd',
            Kind::Other => 'o',
            Kind::Missing => '-',
        }
    }

    /// The kind [`Kind::letter`] wrote.
    pub fn from_letter(c: char) -> Option<Kind> {
        Some(match c {
            'f' => Kind::File,
            'd' => Kind::Dir,
            'o' => Kind::Other,
            '-' => Kind::Missing,
            _ => return None,
        })
    }
}

/// A file read while recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// Size and modification time ([`stat`]) just before it was read: when they are still the
    /// file's, so are its contents (unless it changed within the time's granularity).
    pub stat: Option<(u64, u128)>,
    /// [`content_hash`] of what was read.
    pub hash: String,
}

/// Everything noted while recording, by absolute path ([`crate::relpath::absolute`], so each
/// path has one spelling). The keys are `OsString`s, not `PathBuf`s: a `Path` compares byte by
/// byte up to the first difference and then component by component, and a build notes thousands
/// of paths that share a long prefix (a package in the cache). The maps are in byte order, and a
/// name that isn't UTF-8 keeps its bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Every path probed, with what it was.
    pub probed: BTreeMap<OsString, Kind>,
    /// Every directory listed, with the [`listing_hash`] of its entries then.
    pub listed: BTreeMap<OsString, String>,
    /// Every file read.
    pub read: BTreeMap<OsString, Read>,
    /// Every path resolved ([`canonicalize`]), with the [`content_hash`] of where it led
    /// ([`resolved_hash`]).
    pub resolved: BTreeMap<OsString, String>,
    /// Every directory whose files were all known by one print of their sizes and times
    /// ([`note_tree`]).
    pub trees: BTreeMap<OsString, String>,
}

thread_local! {
    static SEEN: RefCell<Option<Seen>> = const { RefCell::new(None) };
    /// The reads of an earlier recording [`record_reusing`] runs with.
    static KNOWN: RefCell<BTreeMap<OsString, Read>> = const { RefCell::new(BTreeMap::new()) };
}

/// Run `f`, noting what it looks at through this module.
pub fn record<T>(f: impl FnOnce() -> T) -> (T, Seen) {
    record_reusing(BTreeMap::new(), f)
}

/// [`record`], given files an earlier recording read (by absolute path): a file [`read_to_string`]
/// finds with the size and time `known` has for it (settled, so not modified since within the
/// clock's granularity) gets the hash `known` has, instead of hashing its contents again. Only
/// reads made with a size and time old enough to trust (the rule a build stamp checks files by)
/// belong in `known`.
pub fn record_reusing<T>(known: BTreeMap<OsString, Read>, f: impl FnOnce() -> T) -> (T, Seen) {
    let outer = SEEN.with(|s| s.borrow_mut().replace(Seen::default()));
    let outer_known = KNOWN.with(|k| k.replace(known));
    let out = f();
    KNOWN.with(|k| k.replace(outer_known));
    let seen = SEEN.with(|s| std::mem::replace(&mut *s.borrow_mut(), outer));
    (out, seen.unwrap_or_default())
}

/// A recording continued on another thread: a thread the recording one hands work to (the type
/// checker's, which loads the std modules it demands) records with it ([`Carried::record`]),
/// and the recording thread [`merge`]s what it noted.
pub struct Carried {
    known: BTreeMap<OsString, Read>,
}

/// This thread's recording, to continue on another thread; `None` when it is not recording.
pub fn carry() -> Option<Carried> {
    recording().then(|| Carried {
        known: KNOWN.with(|k| k.borrow().clone()),
    })
}

impl Carried {
    /// [`record_reusing`] with the carried recording's earlier reads, on the thread this runs
    /// on: what `f` looks at, for [`merge`] on the recording thread.
    pub fn record<T>(&mut self, f: impl FnOnce() -> T) -> (T, Seen) {
        let ((out, known), seen) = record_reusing(std::mem::take(&mut self.known), || {
            let out = f();
            (out, KNOWN.with(|k| k.take()))
        });
        self.known = known;
        (out, seen)
    }
}

/// Add `seen`, noted on another thread ([`Carried::record`]), to this thread's recording; what
/// this thread noted first is kept.
pub fn merge(seen: Seen) {
    SEEN.with(|s| {
        if let Some(mine) = s.borrow_mut().as_mut() {
            mine.extend(seen);
        }
    });
}

impl Seen {
    /// Add `other`'s notes for paths this has none for.
    pub fn extend(&mut self, other: Seen) {
        for (p, k) in other.probed {
            self.probed.entry(p).or_insert(k);
        }
        for (p, h) in other.listed {
            self.listed.entry(p).or_insert(h);
        }
        for (p, r) in other.read {
            self.read.entry(p).or_insert(r);
        }
        for (p, h) in other.resolved {
            self.resolved.entry(p).or_insert(h);
        }
        for (p, h) in other.trees {
            self.trees.entry(p).or_insert(h);
        }
    }
}

/// Note something about `path` when recording.
fn note(path: &Path, add: impl FnOnce(&mut Seen, OsString)) {
    SEEN.with(|s| {
        if let Some(seen) = s.borrow_mut().as_mut() {
            add(seen, crate::relpath::absolute(path).into_os_string());
        }
    });
}

fn recording() -> bool {
    SEEN.with(|s| s.borrow().is_some())
}

/// What `path` is, noted.
pub fn kind(path: &Path) -> Kind {
    let kind = Kind::of(path);
    note_kind(path, kind);
    kind
}

pub(crate) fn note_kind(path: &Path, kind: Kind) {
    note(path, |seen, p| {
        seen.probed.entry(p).or_insert(kind);
    });
}

/// `path.is_file()`, noted.
pub fn is_file(path: &Path) -> bool {
    kind(path) == Kind::File
}

/// `path.is_dir()`, noted.
pub fn is_dir(path: &Path) -> bool {
    kind(path) == Kind::Dir
}

/// The entries of `dir` (those that could be read), noted.
pub fn read_dir(dir: &Path) -> std::io::Result<Vec<DirEntry>> {
    let entries: Vec<DirEntry> = match std::fs::read_dir(dir) {
        Ok(entries) => entries.flatten().collect(),
        Err(e) => {
            kind(dir);
            return Err(e);
        }
    };
    if recording() {
        let hash = hash_entries(dir, entries.iter());
        note(dir, |seen, p| {
            seen.listed.entry(p).or_insert(hash);
        });
    }
    Ok(entries)
}

/// `std::fs::read_to_string(path)`, noted: its size and time before reading and the hash of
/// what was read.
pub fn read_to_string(path: &Path) -> std::io::Result<String> {
    if !recording() {
        return std::fs::read_to_string(path);
    }
    let before = stat(path).filter(|&(_, time)| settled(time));
    let read = std::fs::read_to_string(path);
    match &read {
        Ok(text) => {
            let hash = known_hash(path, before).unwrap_or_else(|| content_hash(text.as_bytes()));
            note(path, |seen, p| {
                remember(&p, before, &hash);
                seen.read.entry(p).or_insert(Read { stat: before, hash });
            });
        }
        Err(_) => {
            kind(path);
        }
    }
    read
}

/// The hash [`record_reusing`] was given for `path` when it had size and time `stat` then too.
fn known_hash(path: &Path, stat: Option<(u64, u128)>) -> Option<String> {
    let stat = stat?;
    KNOWN.with(|k| {
        let k = k.borrow();
        if k.is_empty() {
            return None;
        }
        let read = k.get(crate::relpath::absolute(path).as_os_str())?;
        (read.stat == Some(stat)).then(|| read.hash.clone())
    })
}

/// Whether a file last modified at `time` (nanoseconds since 1970) was modified long enough
/// before now that a write in the same tick of the file system's clock is over: git's "racily
/// clean" rule, applied when the file is read. A file modified just before (an editor saving as
/// a watcher starts the build) is recorded without its size and time, so its contents are
/// hashed whenever they are checked.
/// Note `path` as read, with size and time `stat` and contents hashing to `hash`
/// ([`content_hash`]), for a caller that knows its contents without reading it: a snapshot that
/// holds the file as it was at that size and time. The same note [`read_to_string`] makes:
/// `stat` is `None` for a file whose time was not settled ([`is_settled`]) when the caller
/// looked at its contents.
pub fn note_read(path: &Path, stat: Option<(u64, u128)>, hash: String) {
    note(path, |seen, p| {
        remember(&p, stat, &hash);
        seen.read.entry(p).or_insert(Read { stat, hash });
    });
}

/// Note that what was made depends on all files below `dir`, whose names, sizes and times have the print
/// `print`: one note in place of one for each file.
pub fn note_tree(dir: &Path, print: &str) {
    note(dir, |seen, dir| {
        seen.trees.entry(dir).or_insert_with(|| print.to_string());
    });
}

/// The hash of `path`'s contents as this thread's recording noted them ([`read_to_string`],
/// [`note_read`]) or as the earlier recording [`record_reusing`] runs with has them, when the
/// file had size and time `stat` then: what a caller that must hash a file the build already
/// read can take instead of reading it again.
pub fn noted_hash(path: &Path, stat: (u64, u128)) -> Option<String> {
    let abs = crate::relpath::absolute(path).into_os_string();
    let noted = (HASHES.lock().ok()?.get(&abs))
        .filter(|(s, _)| *s == stat)
        .map(|(_, h)| h.clone());
    noted.or_else(|| known_hash(path, Some(stat)))
}

/// The hashes notes carried, by absolute path, with the settled size and time each file had:
/// for the process, as the notes are per thread and a build hashes std files on other threads
/// than its load's ([`noted_hash`]).
static HASHES: std::sync::LazyLock<std::sync::Mutex<Hashes>> =
    std::sync::LazyLock::new(Default::default);

/// [`HASHES`]: per absolute path, the settled size and time and the content hash.
type Hashes = std::collections::HashMap<OsString, ((u64, u128), String)>;

/// Keep `hash` as the contents of the file at absolute path `abs` while it has size and time
/// `stat` (settled: the rule [`known_hash`] trusts too).
fn remember(abs: &OsString, stat: Option<(u64, u128)>, hash: &str) {
    let Some(stat) = stat.filter(|&(_, time)| settled(time)) else {
        return;
    };
    if let Ok(mut hashes) = HASHES.lock() {
        hashes.insert(abs.clone(), (stat, hash.to_string()));
    }
}

/// Is modification time `time` (nanoseconds since the epoch) older than the coarsest time a
/// file system keeps? Only then do a file's size and time tell that its contents are unchanged.
pub fn is_settled(time: u128) -> bool {
    settled(time)
}

fn settled(time: u128) -> bool {
    is_settled_at(time, std::time::SystemTime::now())
}

/// [`is_settled`], as of the instant `now`: taken before the first question, where what is asked is to be
/// trusted later.
pub fn is_settled_at(time: u128, now: SystemTime) -> bool {
    const TICK: u128 = 2_000_000_000; // FAT's 2 s, the coarsest time a file system keeps.
    let now = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    time + TICK < now
}

/// `std::fs::canonicalize(path)`, noted.
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(path);
    if recording() {
        let hash = hash_resolved(real.as_deref().ok());
        note(path, |seen, p| {
            seen.resolved.entry(p).or_insert(hash);
        });
    }
    real
}

/// The hash a [`Seen::resolved`] path records of where it leads now.
pub fn resolved_hash(path: &Path) -> String {
    hash_resolved(std::fs::canonicalize(path).ok().as_deref())
}

fn hash_resolved(real: Option<&Path>) -> String {
    let text = real.map_or_else(String::new, |p| p.to_string_lossy().into_owned());
    content_hash(text.as_bytes())
}

/// The hash a [`Read`] records of contents `bytes`: blake3, in hex. Only the build's caches keep
/// it (stamps, the prebuilt std cache, the test cache), each comparing it with this function's
/// again, so a change of function is a miss once. SHA-256 here, over every file a build that
/// can't reuse its stamp reads, was ~11% of a warm build of a small program.
pub fn content_hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// The hash a [`Seen::listed`] directory records of its entries (names and whether each is a
/// directory), but for velt's own output ([`is_output`]); `None` when `dir` cannot be listed.
pub fn listing_hash(dir: &Path) -> Option<String> {
    let entries: Vec<DirEntry> = std::fs::read_dir(dir).ok()?.flatten().collect();
    Some(hash_entries(dir, entries.iter()))
}

fn hash_entries<'a>(dir: &Path, entries: impl Iterator<Item = &'a DirEntry>) -> String {
    let names = entries.map(entry_name);
    hash_names(names.filter(|e| !is_output(dir, e)).collect())
}

/// Is the entry of `dir` the directory velt writes to beside a package, `target/velt` or
/// `target/velt-native`? A build makes it after it listed the package's directory, so a stamp with it
/// said that something changed though the build itself was all that did: the second build of a program
/// whose member package has C sources was made again whole. What is in it is no source.
fn is_output(dir: &Path, (name, is_dir): &(String, bool)) -> bool {
    let has = |output: &str| dir.join(name).join(output).is_dir();
    *is_dir && name == "target" && ["velt", "velt-native"].into_iter().any(has)
}

fn entry_name(e: &DirEntry) -> (String, bool) {
    let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
    (e.file_name().to_string_lossy().into_owned(), is_dir)
}

fn hash_names(mut names: Vec<(String, bool)>) -> String {
    names.sort();
    let mut text = String::new();
    for (name, is_dir) in names {
        text.push_str(&name);
        text.push(if is_dir { '/' } else { '\0' });
    }
    content_hash(text.as_bytes())
}

/// Size and modification time (nanoseconds since 1970) of `path`.
pub fn stat(path: &Path) -> Option<(u64, u128)> {
    stat_of(&std::fs::metadata(path).ok()?)
}

/// [`stat`], of a file's metadata.
pub fn stat_of(meta: &std::fs::Metadata) -> Option<(u64, u128)> {
    let time = meta.modified().ok()?;
    let nanos = time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos();
    Some((meta.len(), nanos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_inside_record() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("a.ts"), "a").unwrap();
        assert!(is_file(&dir.join("a.ts")));
        let ((), seen) = record(|| {
            assert!(is_file(&dir.join("a.ts")));
            assert!(!is_file(&dir.join("b.ts")));
            assert!(!is_dir(&dir.join("a.ts")));
            assert_eq!(read_dir(dir).unwrap().len(), 1);
            assert_eq!(read_to_string(&dir.join("a.ts")).unwrap(), "a");
            assert!(read_to_string(&dir.join("c.ts")).is_err());
        });
        let abs = |n: &str| crate::relpath::absolute(&dir.join(n)).into_os_string();
        assert_eq!(seen.probed[&abs("a.ts")], Kind::File);
        assert_eq!(seen.probed[&abs("b.ts")], Kind::Missing);
        assert_eq!(seen.probed[&abs("c.ts")], Kind::Missing);
        assert_eq!(seen.listed[&abs("")], listing_hash(dir).unwrap());
        let read = &seen.read[&abs("a.ts")];
        assert_eq!(read.hash, content_hash(b"a"));
        // Just written: its size and time are not to be trusted (racily clean).
        assert_eq!(read.stat, None);
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(dir.join("a.ts"))
            .unwrap();
        f.set_modified(old).unwrap();
        let ((), settled) = record(|| {
            read_to_string(&dir.join("a.ts")).unwrap();
        });
        assert_eq!(settled.read[&abs("a.ts")].stat, stat(&dir.join("a.ts")));
        let ((), linked) = record(|| {
            canonicalize(&dir.join("a.ts")).unwrap();
        });
        assert_eq!(
            linked.resolved[&abs("a.ts")],
            resolved_hash(&dir.join("a.ts"))
        );
        // A new entry changes the listing; nothing is recorded any more.
        std::fs::write(dir.join("b.ts"), "").unwrap();
        assert_ne!(seen.listed[&abs("")], listing_hash(dir).unwrap());
        let ((), again) = record(|| ());
        assert_eq!(again, Seen::default());
    }

    /// A build that writes `target/velt` or `target/velt-native` beside a package changed no source; a
    /// directory `target` of the user's is an entry as any other.
    #[test]
    fn a_listing_leaves_velt_s_own_output_out() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("a.ts"), "a").unwrap();
        let ((), seen) = record(|| drop(read_dir(dir).unwrap()));
        let before = listing_hash(dir).unwrap();
        assert_eq!(seen.listed.values().collect::<Vec<_>>(), [&before]);
        for output in ["velt", "velt-native"] {
            std::fs::create_dir_all(dir.join("target").join(output)).unwrap();
            assert_eq!(listing_hash(dir).unwrap(), before, "{output}");
            let (entries, seen) = record(|| read_dir(dir).unwrap());
            assert_eq!(entries.len(), 2, "who lists it sees it");
            assert_eq!(seen.listed.values().collect::<Vec<_>>(), [&before]);
            std::fs::remove_dir_all(dir.join("target")).unwrap();
        }
        std::fs::create_dir_all(dir.join("target/mine")).unwrap();
        assert_ne!(listing_hash(dir).unwrap(), before);
        std::fs::remove_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("target"), "").unwrap();
        assert_ne!(listing_hash(dir).unwrap(), before);
    }

    /// A path is one key however it was spelled, and a recording made under one spelling is
    /// found under another: nothing but `absolute` makes them equal, as the keys are plain bytes.
    #[test]
    fn a_path_is_one_key_however_it_is_spelled() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("a.ts"), "a").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        let file = std::fs::File::options().write(true).open(dir.join("a.ts"));
        file.unwrap().set_modified(old).unwrap();
        let plain = dir.join("a.ts");
        let dotted = format!("{}/./a.ts", dir.display());
        let (_, seen) = record(|| {
            assert!(is_file(&plain));
            assert!(is_file(Path::new(&dotted)));
            read_to_string(&plain).unwrap();
            read_to_string(Path::new(&dotted)).unwrap();
        });
        assert_eq!(seen.probed.len(), 1, "{:?}", seen.probed);
        assert_eq!(seen.read.len(), 1, "{:?}", seen.read);

        let mut known = seen.read.clone();
        for read in known.values_mut() {
            read.hash = "known".to_string();
        }
        let ((), again) = record_reusing(known, || {
            read_to_string(Path::new(&dotted)).unwrap();
        });
        assert_eq!(again.read.values().next().unwrap().hash, "known");
    }

    /// Names that are not UTF-8 stay what they are, each its own key.
    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_keeps_its_bytes() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let tmp = tempfile::tempdir().unwrap();
        let dir = crate::relpath::absolute(tmp.path());
        let named = |last: u8| dir.join(std::ffi::OsStr::from_bytes(&[b'a', last]));
        let ((), seen) = record(|| {
            is_file(&named(0xfe));
            is_file(&named(0xff));
        });
        let mut want = vec![named(0xfe).into_os_string(), named(0xff).into_os_string()];
        want.sort();
        let got: Vec<OsString> = seen.probed.keys().cloned().collect();
        assert_eq!(got, want);
        assert_eq!(*got[1].clone().into_vec().last().unwrap(), 0xff);
    }

    /// A hash a recording noted (a file read, or one a snapshot served) is found from another
    /// thread, while the file has the settled size and time it had then; never for a file just
    /// written or with another size and time.
    #[test]
    fn a_noted_hash_is_found_from_another_thread() {
        let tmp = tempfile::tempdir().unwrap();
        let read_fresh = tmp.path().join("read_fresh.velt");
        let (read, served, fresh) = (
            tmp.path().join("read.velt"),
            tmp.path().join("served.velt"),
            tmp.path().join("fresh.velt"),
        );
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        for (path, src) in [(&read, "r"), (&served, "s")] {
            std::fs::write(path, src).unwrap();
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(old).unwrap();
        }
        std::fs::write(&fresh, "f").unwrap();
        std::fs::write(&read_fresh, "g").unwrap();
        let served_stat = stat(&served).unwrap();
        record(|| {
            read_to_string(&read).unwrap();
            read_to_string(&read_fresh).unwrap();
            note_read(&fresh, stat(&fresh), "served just now".to_string());
            note_read(&served, Some(served_stat), "the snapshot's".to_string());
        });
        let found = |path: &Path| {
            let (path, stat) = (path.to_path_buf(), stat(path).unwrap());
            std::thread::spawn(move || noted_hash(&path, stat))
                .join()
                .unwrap()
        };
        assert_eq!(found(&read), Some(content_hash(b"r")));
        assert_eq!(found(&served).as_deref(), Some("the snapshot's"));
        assert_eq!(found(&read_fresh), None, "read just after it was written");
        assert_eq!(found(&fresh), None, "served just after it was written");
        let (size, time) = stat(&read).unwrap();
        assert_eq!(noted_hash(&read, (size, time + 1)), None, "another time");
        assert_eq!(noted_hash(&read, (size + 1, time)), None, "another size");
    }

    /// What another thread looks at with a carried recording joins the recording once merged,
    /// with the earlier reads the recording was given; without a recording nothing is carried.
    #[test]
    fn a_recording_carried_to_another_thread_joins_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (known, there, missing) = (
            tmp.path().join("known.velt"),
            tmp.path().join("there.velt"),
            tmp.path().join("missing.velt"),
        );
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        for path in [&known, &there] {
            std::fs::write(path, "k").unwrap();
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(old).unwrap();
        }
        assert!(carry().is_none(), "not recording");
        let abs = |p: &Path| crate::relpath::absolute(p).into_os_string();
        let earlier = BTreeMap::from([(
            abs(&known),
            Read {
                stat: stat(&known),
                hash: "from the last build".into(),
            },
        )]);
        let ((), seen) = record_reusing(earlier, || {
            read_to_string(&there).unwrap();
            let mut carried = carry().expect("recording");
            let (k, t, m) = (known.clone(), there.clone(), missing.clone());
            let ((), noted) = std::thread::spawn(move || {
                let noted = carried.record(|| {
                    read_to_string(&k).unwrap();
                    read_to_string(&t).unwrap();
                    is_file(&m);
                });
                assert!(!recording(), "the thread's own state is back");
                noted
            })
            .join()
            .unwrap();
            merge(noted);
        });
        let read = &seen.read[&abs(&known)];
        assert_eq!(read.hash, "from the last build");
        assert_eq!(read.stat, stat(&known));
        assert_eq!(seen.read[&abs(&there)].hash, content_hash(b"k"));
        assert!(seen.probed.contains_key(&abs(&missing)));
    }
}
