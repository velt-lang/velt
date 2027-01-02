//! A version that the running process has built, handed to the process that will run it
//! (docs/internals/design/hot-reload.md, "A version handed over").
//!
//! When a save restarts the program, the running process has just built the new version to find that out.
//! It sends it with its answer, and the supervisor gives it to the next process, which makes machine
//! code of it and starts, and checks the sources once the program runs (`swap/behind.rs`).
//!
//! What crosses is what a build gives, and nothing of the running program: no value, address or thread of
//! it. All that the next process would otherwise find for itself is named here ([`Handed`]), and what it
//! can't make sure of, it doesn't take: then it builds the version, as it does without this.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use velt_common::chunks::{self, Chunks};
use velt_sema::ClosureNames;
use velt_vir::vir::{codec, Program};
use velt_vir::CountedSeed;

use super::handover::ReadFile;
use super::watch::contents_hash;
use crate::driver::{self, HookLibrary};

/// `off`: every restart builds the program again.
pub const HANDS_ENV: &str = "VELT_DEV_HANDS";
/// Set for a host whose supervisor takes a version with an answer that restarts: `velt` may be replaced while
/// `velt dev` runs, and a supervisor that knows of none would read it as the next line.
pub const TAKES_ENV: &str = "VELT_DEV_TAKES";
/// Set for a host whose supervisor restarts the program behind a swap that leaves old code in use
/// (`dev/restart_behind.rs`). Without it such a save restarts at once.
pub const BEHIND_ENV: &str = "VELT_DEV_BEHIND";
/// Set for a process the supervisor has a version for.
pub const HANDED_ENV: &str = "VELT_DEV_HANDED";

/// A built version, and what goes with it.
pub struct Handed {
    pub program: Program,
    /// The counted types it was lowered with (`Carried::seed`).
    pub seed: CountedSeed,
    /// What this version assumed about arguments from its callers.
    pub params: velt_opt::DevParams,
    /// The numbers of its closures, which the next version's keep.
    pub closures: ClosureNames,
    /// Where its calls of std's prebuilt hooks go; `None`: they are compiled in.
    pub library: Option<HookLibrary>,
    /// Likewise std's lasting modules (`driver::lasting`).
    pub lasting: Option<HookLibrary>,
    /// Every source file it was built from, with what was read of it.
    pub files: Vec<ReadFile>,
    /// The program's own files among them, by which an edit is told from another.
    pub own: Vec<PathBuf>,
    /// What its generators and the constants of C headers read (`driver::Session::read_by_generators`).
    pub generators: Vec<String>,
    /// The C libraries its functions name (`driver::Session::c_libs`), which its process loads itself.
    pub c_libs: Vec<String>,
    /// The C headers its constants come from (`KeptCheck::c_inputs`).
    pub c_inputs: Vec<String>,
}

impl Handed {
    /// Opens std's hook libraries that the version calls, which this process's checks take from then on.
    pub fn takes_library(&self) -> Result<(), String> {
        driver::pin_library(self.library.clone())?;
        driver::lasting::pin(self.lasting.clone())
    }

    /// Is what its generators and the constants of its C headers were made from still so? (Its sources are
    /// the supervisor's to watch, and compared behind the program.)
    pub fn holds(&self) -> Result<(), String> {
        let holds =
            driver::stamp::holds(&self.generators) && crate::native::c_inputs_hold(&self.c_inputs);
        (holds.then_some(())).ok_or("what a generator or a C header read changed".into())
    }
}

/// The variables a build reads besides Velt's own.
///
/// A C library is built by the process that loads it, before its program runs; but the constants of a C
/// header are in the program that is handed over, and those are read with the compilers and the system's
/// headers that these name.
pub(super) const READS: [&str; 12] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "SDKROOT",
    "DEVELOPER_DIR",
    "MACOSX_DEPLOYMENT_TARGET",
    "CARGO",
    "RUSTC",
    "CPATH",
    "C_INCLUDE_PATH",
    "INCLUDE",
    "LIB",
];

/// What a process answers for as long as it is as it started: which compiler it is, and what its builds
/// take from its surroundings. A program may change its directory and its environment, which are the
/// compiler's here; and `velt` may be another by now.
#[derive(PartialEq, Eq)]
struct Surroundings {
    dir: Option<PathBuf>,
    env: Vec<(OsString, OsString)>,
}

impl Surroundings {
    fn now() -> Surroundings {
        let counts = |name: &OsString| {
            let name = name.to_string_lossy().to_uppercase();
            name.starts_with("VELT_") || READS.contains(&name.as_str())
        };
        let mut env: Vec<_> = std::env::vars_os().filter(|(n, _)| counts(n)).collect();
        env.sort();
        let dir = std::env::current_dir().ok();
        Surroundings { dir, env }
    }
}

static STARTED: OnceLock<(String, Surroundings)> = OnceLock::new();

/// This process starts: before the program runs, and before anything can have replaced `velt`.
pub fn starts() {
    let _ = STARTED.set((
        crate::build_cache::compiler_identity().hex(),
        Surroundings::now(),
    ));
}

/// Which compiler this process is, as it was when it started.
fn compiler() -> &'static str {
    STARTED.get().map_or("", |s| &s.0)
}

/// Did the program change what this process's builds take from its surroundings?
pub fn moved() -> bool {
    (STARTED.get()).is_none_or(|(_, then)| *then != Surroundings::now())
}

/// Are versions of a program run that another process built?
pub fn on() -> bool {
    !std::env::var(HANDS_ENV).is_ok_and(|v| v == "off" || v == "0")
}

/// Why this process hands no version of its program over, whatever the save; `None`: it does.
pub fn refused() -> Option<&'static str> {
    if !on() {
        return Some("it is off");
    }
    moved().then_some("the program changed its directory or environment")
}

/// For tests: with this set, the versions the supervisor hands over are damaged.
pub const DAMAGE_ENV: &str = "VELT_DEV_DAMAGE_HANDED";

/// `program`, as the supervisor keeps it for the next process.
pub fn kept(mut program: Vec<u8>) -> Arc<Vec<u8>> {
    if let (Some(_), Some(last)) = (std::env::var_os(DAMAGE_ENV), program.last_mut()) {
        *last ^= 1;
    }
    Arc::new(program)
}

/// `program`, a version this process built, for the process that will run it.
pub fn written(
    program: &Program,
    (seed, params): (&CountedSeed, &velt_opt::DevParams),
    closures: &ClosureNames,
    libraries: [Option<&HookLibrary>; 2],
    files: &[ReadFile],
    own: Vec<PathBuf>,
    [generators, c_libs, c_inputs]: [&[String]; 3],
) -> Vec<u8> {
    let mut rest = vec![];
    let out = &mut rest;
    chunks::put(out, &seed.written());
    chunks::put(out, &params.written());
    chunks::put(out, &closures.written());
    for library in libraries {
        chunks::list(out, library.into_iter(), |out, l| {
            let HookLibrary {
                key,
                file,
                symbols,
                entries,
            } = l;
            text(out, key);
            path(out, file);
            chunks::list(out, symbols.iter(), |out, s| text(out, s));
            chunks::list(out, entries.iter(), |out, s| text(out, s));
        });
    }
    chunks::list(out, files.iter(), |out, f| {
        path(out, &f.path);
        chunks::list(out, f.contents.iter(), |out, h| chunks::number(out, *h));
    });
    chunks::list(out, own.iter(), |out, p| path(out, p));
    for all in [generators, c_libs, c_inputs] {
        chunks::list(out, all.iter(), |out, s| text(out, s));
    }
    chunks::put(out, &codec::encode_packed(program));
    let mut all = Vec::with_capacity(rest.len() + 128);
    text(&mut all, compiler());
    chunks::number(&mut all, contents_hash(&rest));
    all.extend(rest);
    all
}

fn text(out: &mut Vec<u8>, s: &str) {
    chunks::put(out, s.as_bytes());
}

fn path(out: &mut Vec<u8>, p: &std::path::Path) {
    chunks::put(out, p.as_os_str().as_encoded_bytes());
}

/// The version another process wrote. Which compiler that was, and whether the bytes are whole, is asked
/// before anything is made of them.
pub fn read(bytes: &[u8]) -> Result<Handed, String> {
    let mut c = Chunks(bytes);
    let by = c.text().ok_or("it is not whole")?;
    if by != compiler() {
        return Err("another `velt` built it".into());
    }
    if c.number() != Some(contents_hash(c.0)) {
        return Err("it is damaged".into());
    }
    let handed = parts(&mut c).filter(|_| c.0.is_empty());
    // (`DevSession::load` verifies the program before it makes code of it.)
    handed.ok_or("it can't be read".into())
}

fn parts(c: &mut Chunks) -> Option<Handed> {
    let path = |c: &mut Chunks| Some(PathBuf::from(os_text(c.bytes()?)?));
    let seed = CountedSeed::read(c.bytes()?)?;
    let params = velt_opt::DevParams::read(c.bytes()?)?;
    let closures = ClosureNames::read(c.bytes()?)?;
    let mut library = || {
        let library = c.list(|c| {
            Some(HookLibrary {
                key: c.text()?,
                file: path(c)?,
                symbols: c.list(Chunks::text)?,
                entries: c.list(Chunks::text)?,
            })
        });
        library.map(|l| l.into_iter().next())
    };
    let (library, lasting) = (library()?, library()?);
    let files = c.list(|c| {
        Some(ReadFile {
            path: path(c)?,
            contents: c.list(Chunks::number)?.pop(),
        })
    })?;
    Some(Handed {
        seed,
        params,
        closures,
        library,
        lasting,
        files,
        own: c.list(path)?,
        generators: c.list(Chunks::text)?,
        c_libs: c.list(Chunks::text)?,
        c_inputs: c.list(Chunks::text)?,
        program: codec::decode_packed(c.bytes()?)?,
    })
}

/// A path's bytes as they are in this process of the same executable.
fn os_text(bytes: &[u8]) -> Option<OsString> {
    #[cfg(unix)]
    return Some(std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec()));
    // (One that isn't Unicode is another path then, which is no file: the version is built.)
    #[cfg(not(unix))]
    String::from_utf8(bytes.to_vec()).ok().map(OsString::from)
}

/// Takes the version the supervisor has for this process, ready to be loaded: std's hook libraries are open.
pub fn take(socket: &std::ffi::OsStr) -> Result<Handed, String> {
    let bytes = super::handover::program::ask(socket).map_err(|e| e.to_string())?;
    let handed = read(&bytes)?;
    drop(bytes);
    handed.takes_library()?;
    Ok(handed)
}

#[cfg(test)]
#[path = "handed_tests.rs"]
mod tests;
