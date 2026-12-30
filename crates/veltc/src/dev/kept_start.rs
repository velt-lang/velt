//! The version `velt dev` ran last, on disk: the next start of an unchanged program runs it
//! (docs/internals/design/hot-reload.md, "A version kept on disk").
//!
//! The bytes are those of a version that is handed over (`dev/handed.rs`), and what follows is the same too:
//! the process makes machine code of it, starts the program, and checks it against its sources behind the
//! program (`swap/behind.rs`). What is new here is when nobody has to ask the sources first:
//!
//! - The file is the program's one, named by its input. It holds the *key* of the start that wrote it
//!   ([`Place::of`]): the compiler, std, the packages as they are resolved, the options, the directory and the variables a build reads.
//! - It holds a build's *stamp* (`driver/stamp.rs`) of what the build looked at besides the source files:
//!   where imports were looked for, the manifests, lockfiles and workspace, std's files by size and time, and
//!   what generators and the constants of C headers read. The source files themselves have the hash of what
//!   was read, as in every version that is handed over.
//! - It is written behind the running program, beside its place, and renamed: a process that is killed leaves
//!   the file that was there, the new one, or none. A checksum is asked before anything is read.
//!
//! Whatever doesn't hold, the program is built as ever, and only `-v` says why. A changed file is no
//! exception: the version before the change is never shown.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use std::collections::HashSet;
use velt_build_cache::{Key, KeyHasher};
use velt_codegen_cl::Called;
use velt_common::chunks::{self, Chunks};

use super::handed::{self, Handed};
use super::handover::ReadFile;
use super::watch::contents_hash;
use crate::backend::Backend;
use crate::driver::{project_settled, stamp, BuildOptions, Looked, Session};
use crate::style::{enabled, Stream};

/// `off`: no version is kept, and none that was is run. A number (tests): [`AFTER_A_SAVE`] in milliseconds.
pub const KEEP_ENV: &str = "VELT_DEV_KEEP";

/// The build cache's kind of file.
const KIND: &str = "dev-start";
const HEADER: &str = "velt-dev-start 1";

/// `off`: a start makes the code of every function before the program runs, also of those the last start did not
/// call. For tests: with `fails` and `panics` making the others does so.
pub const LATE_ENV: &str = "VELT_DEV_LATE";

/// When the functions a start called are written for the next: once soon, for a program that is ended soon.
const AFTER_ITS_START: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(4)];

/// So long nobody saved: then the version that runs is written in place of the one a save made old.
const AFTER_A_SAVE: Duration = Duration::from_secs(30);

/// How often, and how many times, a version waits for std's hook library ([`Keeper::waits`]).
const LIBRARY: (Duration, u32) = (Duration::from_secs(1), 10);

/// [`AFTER_A_SAVE`], or what [`KEEP_ENV`] says.
pub fn after_a_save() -> Duration {
    let set = std::env::var(KEEP_ENV).ok().and_then(|v| v.parse().ok());
    set.map_or(AFTER_A_SAVE, Duration::from_millis)
}

/// The part of the build cache's limit that all programs' versions may take: one of a large program takes
/// more than most of what is there, and pushes out what is older.
const SHARE: u64 = 4;

/// Where a program's version is kept, and under which key.
#[derive(Clone)]
pub struct Place {
    file: PathBuf,
    key: Key,
}

/// A version that was kept, and what goes with the build that made it.
pub struct Kept {
    pub version: Handed,
    pub stamp: String,
    /// The warnings it gave.
    pub said: String,
}

impl Place {
    /// The place of the program `opts` builds; `None`: nothing is kept.
    pub fn of(opts: &BuildOptions) -> Option<Place> {
        if std::env::var(KEEP_ENV).is_ok_and(|v| v == "off" || v == "0") || !stamp::enabled() {
            return None;
        }
        let cache = crate::build_cache::cache()?;
        let input = std::path::absolute(&opts.input).ok()?;
        let name = Key::of(&[KIND.as_bytes(), input.as_os_str().as_encoded_bytes()]);
        let std = velt_loader::std_root()?;
        let imports = std::fs::read(std.join(vpm::imports::STD_IMPORTS_FILE)).ok()?;
        let mut h = KeyHasher::new();
        h.part(HEADER.as_bytes());
        h.part(&stamp::options_key(opts, Backend::Cranelift).0);
        h.part(std.as_os_str().as_encoded_bytes()).part(&imports);
        // The packages as they are resolved now: by the manifests, and by local files, which may lie anywhere.
        h.part(format!("{:?}", opts.packages).as_bytes());
        // The places its messages name are as this directory shows them.
        h.part(format!("{:?}", std::env::current_dir().ok()?).as_bytes());
        let set = handed::READS.map(std::env::var_os);
        h.part(format!("{set:?}").as_bytes());
        let (warm, colored) = (super::swap::warm_enabled(), enabled(Stream::Stderr));
        h.part(format!("{warm} {colored}").as_bytes());
        Some(Place {
            file: cache.own_dir(KIND).join(name.hex()),
            key: h.finish(),
        })
    }

    /// The version kept there, if its sources are what they were: ready to be loaded. `None`: there is none.
    pub fn take(&self) -> Result<Option<Kept>, String> {
        let bytes = match std::fs::read(&self.file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let Some((stamp, said, version)) = parts(&bytes) else {
            self.drop_it();
            return Err("it is damaged".into());
        };
        // (Every time in the stamp is of a file that was settled when it was read.)
        if stamp::check(&stamp, &self.key, Some(u128::MAX)).is_none() {
            return Err("what it was built from or with changed".into());
        }
        let version = handed::read(version).inspect_err(|_| self.drop_it())?;
        if let Some(f) = version.files.iter().find(|f| !f.is_current()) {
            return Err(format!("{} changed", f.path.display()));
        }
        version.takes_library()?;
        if let Some(cache) = crate::build_cache::cache() {
            cache.used_own(&self.file);
        }
        Ok(Some(Kept {
            version,
            stamp,
            said,
        }))
    }

    /// The functions the program's last start called (`velt_codegen_cl::called_as`); none where that isn't known.
    /// Only the order goes by it in which code is made, so it needn't be of this very program.
    pub fn called(&self) -> HashSet<u64> {
        let off = std::env::var(LATE_ENV).is_ok_and(|v| v == "off" || v == "0");
        let bytes = (!off).then(|| std::fs::read(self.calls()).ok()).flatten();
        let list = bytes.as_deref().and_then(calls_in).unwrap_or_default();
        list.into_iter().collect()
    }

    fn calls(&self) -> PathBuf {
        self.file.with_extension("calls")
    }

    /// Writes for the next start what the program has called some seconds from now.
    pub fn notes_calls(self, called: Called) {
        let write = move || {
            stands_back();
            let mut last = 0;
            for wait in AFTER_ITS_START {
                std::thread::sleep(wait);
                let now = called.now();
                if now.len() != last && self.put_calls(&now).is_ok() {
                    last = now.len();
                }
            }
        };
        // (Without the thread the next start makes all code first.)
        let _ = std::thread::Builder::new()
            .name("velt-dev-calls".into())
            .spawn(write);
    }

    /// Writes the list `called`, also where no version was kept yet.
    fn put_calls(&self, called: &[u64]) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_whole(&self.calls(), &calls_of(called))
    }

    /// Takes the version there away: it is damaged, or not what its sources give.
    pub fn drop_it(&self) {
        let _ = std::fs::remove_file(&self.file);
    }

    /// Writes `bytes` there, whole or not at all, and makes room for them.
    fn put(&self, bytes: &[u8]) -> Result<(), String> {
        let cache = crate::build_cache::cache().ok_or("there is no build cache")?;
        let most = cache.limit() / SHARE;
        if bytes.len() as u64 > most {
            return Err(format!("more than {most} bytes"));
        }
        let failed = |e: std::io::Error| e.to_string();
        let dir = cache.own_dir_for_write(KIND).map_err(failed)?;
        make_room(&dir, &self.file, most - bytes.len() as u64);
        write_whole(&self.file, bytes).map_err(failed)
    }
}

/// Writes `file` whole or not at all.
fn write_whole(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // (Another write of this process may not be done.)
    static WRITES: AtomicU32 = AtomicU32::new(0);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let beside = file.with_extension(format!("{}-{n}.tmp", std::process::id()));
    let moved = std::fs::write(&beside, bytes).and_then(|()| std::fs::rename(&beside, file));
    moved.inspect_err(|_| {
        let _ = std::fs::remove_file(&beside);
    })
}

/// The bytes of a list of functions, after their checksum.
fn calls_of(list: &[u64]) -> Vec<u8> {
    let mut all = vec![];
    chunks::list(&mut all, list.iter(), |out, n| chunks::number(out, *n));
    let mut out = vec![];
    chunks::number(&mut out, contents_hash(&all));
    out.extend(all);
    out
}

/// What [`calls_of`] wrote.
fn calls_in(bytes: &[u8]) -> Option<Vec<u64>> {
    let mut c = Chunks(bytes);
    (c.number()? == contents_hash(c.0)).then_some(())?;
    c.list(Chunks::number)
}

/// Removes the files of `dir` but `file`, the oldest first, until they take at most `left` bytes; and those
/// a killed process left half written.
fn make_room(dir: &Path, file: &Path, left: u64) {
    const HALF_WRITTEN: Duration = Duration::from_secs(600);
    let mut there: Vec<(SystemTime, u64, PathBuf)> = (std::fs::read_dir(dir).into_iter().flatten())
        .filter_map(|e| {
            let e = e.ok()?;
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .filter(|(.., path)| path != file && *path != file.with_extension("calls"))
        .collect();
    there.sort_unstable_by_key(|(time, ..)| std::cmp::Reverse(*time));
    let mut taken = 0;
    for (time, len, path) in there {
        let half = path.extension().is_some_and(|e| e == "tmp");
        taken += len;
        let old = half && time.elapsed().is_ok_and(|t| t > HALF_WRITTEN);
        if old || !half && taken > left {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The file's bytes: a checksum of the stamp and the text, these, and `version`, which has its own.
fn whole(stamp: &str, said: &str, version: &[u8]) -> Vec<u8> {
    let mut front = vec![];
    chunks::put(&mut front, stamp.as_bytes());
    chunks::put(&mut front, said.as_bytes());
    let mut all = Vec::with_capacity(front.len() + version.len() + 64);
    chunks::put(&mut all, HEADER.as_bytes());
    chunks::number(&mut all, contents_hash(&front));
    chunks::put(&mut all, &front);
    all.extend(version);
    all
}

/// What [`whole`] wrote, but for the version, which `handed::read` looks at.
fn parts(bytes: &[u8]) -> Option<(String, String, &[u8])> {
    let mut c = Chunks(bytes);
    (c.text()? == HEADER).then_some(())?;
    let sum = c.number()?;
    let front = c.bytes()?;
    (sum == contents_hash(front)).then_some(())?;
    let mut f = Chunks(front);
    Some((f.text()?, f.text()?, c.0))
}

/// What a process knows of the version it runs that the next start needs, and whether it is written.
#[derive(Default)]
pub struct Keeper {
    place: Option<Place>,
    /// The stamp of what the last cold build looked at: a save that is checked from it looks at no more.
    stamp: Option<String>,
    files: Vec<ReadFile>,
    said: String,
    /// The version that runs isn't the one that is written, and is once so long nobody saved.
    due: Option<Duration>,
    waited: u32,
}

impl Keeper {
    /// Of a version that `place` had, or that was handed to this process.
    pub fn of(place: Option<Place>, stamp: Option<String>, files: &[ReadFile]) -> Keeper {
        Keeper {
            place,
            stamp,
            files: files.to_vec(),
            ..Keeper::default()
        }
    }

    /// The version `sess` built runs now, of `files`. `after`: when it is written, if nobody saves.
    pub fn runs(&mut self, sess: &mut Session, files: &[ReadFile], after: Duration) {
        let Some(place) = &self.place else { return };
        if let Some(looked) = sess.looked.take() {
            self.stamp = stamp_of(place, looked, files, &sess.generator_inputs);
        }
        self.files = files.to_vec();
        let own = files.iter().filter(|f| f.contents.is_some());
        debug_assert!(own.count() > 0, "ICE: a version of no file");
        self.said = crate::commands::reported(sess);
        // (Something outside the program may have made it report.)
        self.due = (sess.generator_reports.is_empty()).then_some(after);
    }

    /// Is nothing known of what its build looked at, as of a version another process of this `velt dev` built?
    pub fn is_new(&self) -> bool {
        self.stamp.is_none()
    }

    /// So long nobody has to have saved before the version that runs is written; `None`: it is.
    pub fn due(&self) -> Option<Duration> {
        self.due
    }

    /// The version isn't written yet, as a better one may be made soon: is it looked at again?
    pub fn waits(&mut self) -> bool {
        self.waited += 1;
        self.due = Some(LIBRARY.0);
        self.waited <= LIBRARY.1
    }

    /// Writes the version that runs, whose bytes `version` gives, on a thread that stands back for others.
    pub fn keep(
        &mut self,
        version: impl FnOnce(&[ReadFile]) -> Result<Vec<u8>, String>,
        verbose: bool,
    ) {
        self.due = None;
        let say = move |said: std::fmt::Arguments| {
            if verbose {
                crate::style::line(format_args!("velt dev: {said}"));
            }
        };
        let Some(place) = self.place.clone() else {
            return;
        };
        let Some(stamp) = &self.stamp else {
            let why = "a manifest, a lockfile or the workspace had just changed when it was built";
            return say(format_args!("this version is not kept: {why}"));
        };
        let start = Instant::now();
        let bytes = match version(&self.files) {
            Ok(version) => whole(stamp, &self.said, &version),
            Err(why) => return say(format_args!("this version is not kept: {why}")),
        };
        let took = start.elapsed().as_millis();
        let write = move || {
            stands_back();
            match place.put(&bytes) {
                Ok(()) => say(format_args!(
                    "kept this version for the next start: {} bytes, made in {took} ms, written after {} ms",
                    bytes.len(),
                    start.elapsed().as_millis()
                )),
                Err(why) => say(format_args!("this version is not kept: {why}")),
            }
        };
        // (Without the thread nothing is kept.)
        let _ = std::thread::Builder::new()
            .name("velt-dev-keep".into())
            .spawn(write);
    }

    /// The version that ran was not what its sources give: the next start builds it.
    pub fn unlike(&mut self) {
        if let Some(place) = self.place.take() {
            place.drop_it();
        }
    }
}

/// This thread's work waits for others': the program's and a save's. (Elsewhere a thread's own niceness can't
/// be set so.)
fn stands_back() {
    #[cfg(target_os = "linux")]
    // SAFETY: changes this thread's scheduling priority only; a failure leaves it as it was.
    unsafe {
        libc::nice(10);
    }
}

/// The stamp of `looked`, without the source `files`, whose text the version has the hash of. `None`: a
/// project file changed as the build began, so the packages may be from before that.
fn stamp_of(
    place: &Place,
    looked: Looked,
    files: &[ReadFile],
    generators: &[String],
) -> Option<String> {
    let Looked {
        mut seen,
        project,
        began,
    } = looked;
    if !project_settled(&project, began) {
        return None;
    }
    for f in files.iter().filter(|f| f.contents.is_some()) {
        let path = vpm::relpath::absolute(&f.path).into_os_string();
        seen.read.remove(&path);
    }
    let none = velt_common::SourceMap::default();
    Some(stamp::check_text(&place.key, &none, &seen, generators))
}

#[cfg(test)]
#[path = "kept_start_tests.rs"]
mod tests;
