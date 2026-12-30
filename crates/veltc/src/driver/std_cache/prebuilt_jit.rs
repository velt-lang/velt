//! Prebuilt hook modules under `velt dev`'s JIT (#2196): the objects a debug build of the host
//! would link, linked into one shared library that the JIT host loads; the program's code calls
//! their entry points there (velt_codegen_cl `hook_libraries.rs`), so the modules are compiled
//! into no program. The library calls the mimalloc inside `velt`, which exports its functions
//! for it (veltc `build.rs`): one allocator.
//!
//! **Which modules.** A module stays in the program when live code may hold the address of one
//! of its functions, or when the module keeps state of its own that the running program holds: a
//! reload that moved it between the program and a library would restart the program
//! (velt_codegen_cl `dev/classify.rs`: a function live values may call was removed), or leave
//! the program's state in the other copy (every version of a `velt dev` program shares the
//! program's one copy of a word, a library has its own): module state would start over, and
//! threads that never return (workers in a loop) would park and read through one copy while
//! reloaded code wakes and writes through the other. Those are the modules whose manifest has
//! `held` lines (`prebuilt_object::held`): the executor, std's writer (its exit flush, handed to the C
//! library, and its buffers), the mutex slow path (its thread end call, handed to `pthread_key_create`,
//! and its park table and reader list), the blocks of module state (their table), and the
//! process's arguments (kept once read). They are in a second library, which stays for the life of the
//! process ([`lasting`]). Every other prebuilt module whose object the cache or
//! the toolchain has is in the library, where `velt` defines the words of the process statics it imports (its `static` lines): `velt`
//! exports them (src/dev/process_statics.rs), and the JIT session takes them for the program's,
//! so the program and every library loaded in the process use the same words. The loader can't
//! resolve a symbol defined in the JIT's memory, so the library defines the objects' thread-local
//! values (their `tls` lines) itself, in one more unit compiled at the link (velt_codegen_llvm
//! `tls_library.rs`), with both accessors of each, exported; a JIT program that uses one of
//! those values calls its accessors there (velt_codegen_cl `module.rs`), so each thread has one
//! value. A library replaced after a std edit starts its values over. The objects keep their
//! `initialexec` accesses, which a linked program needs: on Linux a library opened at run time
//! takes them from the C library's spare static thread-local space, which their few words fit.
//! Each library takes some (about 0x90 bytes) and is never closed: once a long run of std edits
//! has used that space up, a library no longer loads, and the modules are compiled in (the
//! fallback).
//!
//! **One library.** At a check's first lookup of a hook, the objects of every such module that
//! the cache or the toolchain has make one library (velt_link `hook_library.rs`): one link per
//! std state and one load at each start. Where the cache lacks it, it is linked in the background
//! ([`link_in_background`]) and this check compiles the modules in, so no start waits for the
//! linker; the next start or reload loads it. Its key is the objects' keys, which cover the
//! compiler (`build_cache::compiler_identity`), the target, the CPU and the std files: a changed
//! std file gives another key and another file (a loaded library is never replaced, which
//! Windows can't do). It is stored in the build cache through a temporary file and a rename
//! (`Cache::put_file`), so two `velt dev` at once each see a whole file, and garbage collection
//! sweeps it as any entry.
//!
//! **Warm reloads.** One (`driver/warm.rs`) builds on the running version, whose modules are where
//! its cold check found them, and looks for nothing. Where that check compiled the modules in
//! because their library was still to be linked, the library is there soon after, and the program
//! runs the JIT's code of std's hooks, which is slower than the objects', until a cold check: the
//! first edit after the link of a program that is small, whose cold check is quick, is checked
//! cold for it ([`waits`]). A large one keeps its warm reloads, and takes the library at its next
//! cold check or start.
//!
//! A std file of the library's modules that was edited refuses them, until a cold check has taken
//! another library or compiled the modules in ([`library_file_changed`]). Its files are kept with the
//! check that took it: a cold check that fails leaves the program on the library it has.
//!
//! **A reload that takes it.** std's hooks can't unwind through the library's entries, so the code
//! that calls them is another there: that of `main`, which already ran, among it. A reload that would
//! restart the program and is the one that takes the library is built once more with the modules
//! compiled in, as the running version has them ([`decline`]): the library alone never costs the
//! program its state. The process leaves the library then; the next start takes it.
//!
//! **Fallback.** No build cache, no linker (or no clang for the thread-local values' unit), a link
//! that fails or a library that doesn't load: every module is a miss, compiled into the program as
//! before, and `-v` says why. Never an error.

use std::sync::OnceLock;

use super::*;

/// The build cache's kind for hook libraries.
const LIB_KIND: &str = "stdhooklib";
/// The first part of a library's key.
const LIB_HEADER: &str = "velt prebuilt hook library 2";

/// The std files of the modules in the library the last check took, as build-stamp `file` entries of
/// what they were then; empty when it took none.
static LIBRARY_FILES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn entries() -> std::sync::MutexGuard<'static, Vec<String>> {
    LIBRARY_FILES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The entries of the std files whose modules the last check took from a hook library: a check that
/// is kept keeps them (`KeptCheck::library_files`), as the reloads made from it load nothing of
/// those modules, whatever library a later check that fails looked at.
pub(crate) fn library_entries() -> Vec<String> {
    entries().clone()
}

/// The files of `entries`, for `velt dev` to watch: the program's own don't include them.
pub(crate) fn library_files(entries: &[String]) -> Vec<PathBuf> {
    (entries.iter())
        .filter_map(|entry| Some(PathBuf::from(entry.split_once('\t')?.1)))
        .collect()
}

/// The first file of `entries` that isn't what the library was compiled from any more: the program
/// has to be checked again without it.
pub(crate) fn library_file_changed(entries: &[String]) -> Option<PathBuf> {
    let changed = (entries.iter()).find(|entry| unchanged(entry, vpm::probe::stat).is_none())?;
    Some(PathBuf::from(changed.split_once('\t')?.1))
}

/// The key of the library the last check compiled the modules in for want of, while it is linked,
/// and whether it is there now.
static WANTED: std::sync::Mutex<Option<(Key, bool)>> = std::sync::Mutex::new(None);

fn wanted() -> std::sync::MutexGuard<'static, Option<(Key, bool)>> {
    WANTED.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `-v` calls the two libraries.
pub(crate) const REPLACED: &str = "std's prebuilt hook library";
pub(crate) const LASTING: &str = "the library of std's lasting modules";

/// The modules no library has yet: a program compiles in what it uses of them.
pub(super) const IN_NONE: [&str; 2] = [prebuilt::TLS, prebuilt::REGEX];

/// Is the library there whose modules the last check compiled in only because it wasn't?
pub(crate) fn waits() -> bool {
    matches!(*wanted(), Some((_, true)))
}

/// Is that library still being linked, or did that fail?
pub(crate) fn is_linked() -> bool {
    matches!(*wanted(), Some((_, false)))
}

/// Where this process's versions have the library's modules ([`decline`]).
struct Taken {
    /// The last check took them from the library.
    checked: bool,
    /// The running version has them there.
    running: bool,
    /// No check takes the library any more.
    declined: bool,
}

static TAKEN: std::sync::Mutex<Taken> = std::sync::Mutex::new(Taken {
    checked: false,
    running: false,
    declined: false,
});

fn taken() -> std::sync::MutexGuard<'static, Taken> {
    TAKEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A hook library a version was checked with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookLibrary {
    /// Its key, in hexadecimal.
    pub key: String,
    pub file: PathBuf,
    /// The entry points taken from it.
    pub symbols: Vec<String>,
    /// The std files it was compiled from, as build-stamp entries ([`library_entries`]).
    pub entries: Vec<String>,
}

/// The library of the last check that found one, and the one this process keeps to ([`pin`]).
static FOUND: std::sync::Mutex<Option<HookLibrary>> = std::sync::Mutex::new(None);
static PINNED: std::sync::Mutex<Option<HookLibrary>> = std::sync::Mutex::new(None);

fn locked(
    of: &'static std::sync::Mutex<Option<HookLibrary>>,
) -> std::sync::MutexGuard<'static, Option<HookLibrary>> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The library the last check took std's modules from; `None`: it compiled them in.
pub(crate) fn library_checked() -> Option<HookLibrary> {
    let checked = taken().checked;
    locked(&FOUND).clone().filter(|_| checked)
}

/// This process runs a version that another one checked with `library`, or with std's modules compiled
/// in (`None`): it opens that very library, and its own checks take no other, or this version would
/// not be what its sources give.
pub(crate) fn pin(library: Option<HookLibrary>) -> Result<(), String> {
    let Some(library) = library else {
        taken().declined = true;
        return Ok(());
    };
    if let Some(changed) = library_file_changed(&library.entries) {
        return Err(format!("{} changed", changed.display()));
    }
    velt_codegen_cl::load_hook_library(&library.file, &library.symbols)?;
    *entries() = library.entries.clone();
    *locked(&PINNED) = Some(library);
    let mut taken = taken();
    (taken.checked, taken.running) = (true, true);
    Ok(())
}

/// The version of the last check runs now.
pub(crate) fn runs() {
    let mut taken = taken();
    taken.running = taken.checked;
}

/// The version of the last check would restart the program. Is it the one that takes the library,
/// which the running version doesn't have? Then no check of this process takes it any more, and the
/// reload is to be built again.
pub(crate) fn decline() -> bool {
    let mut taken = taken();
    let declines = taken.checked && !taken.running && !taken.declined;
    taken.declined |= declines;
    declines
}

/// The library of `key` is linked and open.
fn is_there(key: Key) {
    if let Some((k, there)) = &mut *wanted() {
        *there |= *k == key;
    }
}

/// A new directory in the temporary directory that only this user can write to, removed when
/// dropped; named as pin directories are, so a sweep of stale pins takes one a killed build left.
fn private_dir() -> Option<Pinned> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("{PIN_PREFIX}lib-{}-{n}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    #[cfg(unix)]
    let created =
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&dir);
    #[cfg(not(unix))]
    let created = std::fs::DirBuilder::new().create(&dir);
    created.ok().map(|()| Pinned(dir))
}

/// Modules (table entries) and their objects.
type Modules = Vec<(&'static str, Found)>;

/// A JIT finder's library ([`Finder::for_jit`]).
pub(super) struct Library {
    /// Say under `-v` why there is none.
    verbose: bool,
    /// The modules whose objects the loaded library holds, once looked for.
    modules: OnceLock<Modules>,
}

impl Library {
    /// A library not looked for yet (`verbose`: `-v`).
    pub(super) fn new(verbose: bool) -> Library {
        Library {
            verbose,
            modules: OnceLock::new(),
        }
    }
}

impl Finder {
    /// The finder of a check for `velt dev`'s JIT with `opts` (`verbose`: `-v`), `None` where it
    /// uses no prebuilt objects: it looks up what a debug build would.
    pub(crate) fn for_jit(opts: &BuildOptions, verbose: bool) -> Option<Finder> {
        entries().clear();
        lasting::begins();
        let mut finder = Finder::new(opts, false)?;
        finder.jit = Some(Library::new(verbose));
        Some(finder)
    }

    /// The object of module `module_entry` where `library` holds it, loading the library at the
    /// first lookup.
    pub(super) fn in_library(&self, library: &Library, module_entry: &str) -> Option<Found> {
        let modules = library.modules.get_or_init(|| {
            let or_say = |found: Result<Modules, String>, what: &str| {
                found.unwrap_or_else(|why| {
                    if library.verbose {
                        crate::style::line(format_args!(
                            "velt: std's {what} are compiled in: {why}"
                        ));
                    }
                    vec![]
                })
            };
            let (found, lasting) = self.qualifying();
            let mut all = or_say(self.lasting(lasting), "lasting modules");
            all.extend(or_say(self.library(found), "prebuilt hook modules"));
            all
        });
        (modules.iter())
            .find(|(m, _)| *m == module_entry)
            .map(|(_, f)| f.clone())
    }

    /// Load the library of the modules `found` (module docs) from the cache. One the cache lacks is
    /// linked in the background, for the checks that follow; this one compiles the modules in.
    pub(super) fn library(&self, found: Modules) -> Result<Modules, String> {
        *wanted() = None;
        taken().checked = false;
        if taken().declined {
            return Err("a reload with their library would restart the program".into());
        }
        if found.is_empty() {
            return Err("the build cache has none of their objects".into());
        }
        let key = self.key_of(LIB_HEADER, &found)?;
        let pinned = locked(&PINNED).clone().filter(|p| p.key == key.hex());
        if let Some(pinned) = pinned {
            velt_codegen_cl::load_hook_library(&pinned.file, &pinned.symbols)?;
            self.takes(pinned);
            return Ok(found);
        }
        let library = self.linked_library(Link {
            objects: found.iter().map(|(_, f)| f.object.clone()).collect(),
            thread_locals: thread_locals(&found),
            ..self.link_of(key)?
        })?;
        let mut symbols: Vec<String> = (found.iter())
            .flat_map(|(m, _)| prebuilt::of_module(m).map(|(_, h)| prebuilt::symbol(h)))
            .collect();
        symbols.extend(accessors(&thread_locals(&found)));
        velt_codegen_cl::load_hook_library(&library, &symbols)
            .map_err(|e| format!("their library does not load: {e}"))?;
        self.takes(HookLibrary {
            key: key.hex(),
            file: library,
            symbols,
            entries: files_of(&found),
        });
        Ok(found)
    }

    /// A link of `key`'s library of nothing yet, which is [`REPLACED`].
    fn link_of(&self, key: Key) -> Result<Link, String> {
        Ok(Link {
            target: self.target.clone(),
            cache: self.cache.ok_or("the build cache is off")?,
            key,
            objects: vec![],
            thread_locals: vec![],
            words: vec![],
            name: REPLACED,
            verbose: self.jit.as_ref().is_some_and(|l| l.verbose),
        })
    }

    /// The library `link` makes, in the build cache; `Err`: it is linked in the background, or can't be.
    fn linked_library(&self, link: Link) -> Result<PathBuf, String> {
        let (cache, key, verbose, name) = (link.cache, link.key, link.verbose, link.name);
        let Some(library) = cache.path_of(LIB_KIND, &key) else {
            if name == REPLACED {
                *wanted() = Some((key, false));
            }
            link_in_background(link);
            return Err("their library is being linked, for the next start or reload".into());
        };
        // One that imports from another executable (copied from another `velt`'s cache entry)
        // never loads here: out of the cache, and linked again for this one, or every start
        // would refuse it again.
        if let Some(foreign) = velt_codegen_cl::hook_library_foreign_import(&library) {
            if !cache.remove_file(LIB_KIND, &key) {
                return Err(format!(
                    "their library {foreign}, and stays in the build cache"
                ));
            }
            link_in_background(link);
            return Err(format!(
                "their library {foreign}: it is linked again, for the next start or reload"
            ));
        }
        if verbose && velt_codegen_cl::hook_library_open(&library) {
            crate::style::line(format_args!("velt: {name} is open already"));
        }
        Ok(library)
    }

    /// The key of the library of the modules `found`, after `header`.
    pub(super) fn key_of(&self, header: &str, found: &Modules) -> Result<Key, String> {
        let mut key = KeyHasher::new();
        key.part(header.as_bytes());
        // A Windows library imports from the executable by its file name (velt_link
        // `hook_library.rs`): one renamed `velt` loads a library of its own name.
        if velt_link::TargetOs::from_triple(&self.target) == Some(velt_link::TargetOs::Windows) {
            key.part(host_exe_name()?.as_bytes());
        }
        for (m, f) in found {
            key.part(m.as_bytes())
                .part(&object_key(&self.lookup_key(m), &f.files).0);
        }
        Ok(key.finish())
    }

    /// This check has std's modules in `library`.
    fn takes(&self, library: HookLibrary) {
        entries().extend(library.entries.iter().cloned());
        *locked(&FOUND) = Some(library);
        taken().checked = true;
    }

    /// The objects of the modules that qualify (module docs), and those of the lasting ones ([`lasting`]).
    pub(super) fn qualifying(&self) -> (Modules, Modules) {
        let mut modules: Vec<&'static str> = (HOOKS.iter())
            .filter(|h| h.prebuilt)
            .map(|h| h.module_entry)
            .filter(|m| !IN_NONE.contains(m))
            .collect();
        modules.sort_unstable();
        modules.dedup();
        let found = |m| Some((m, self.find(m).ok()?));
        let found: Modules = modules.into_iter().filter_map(found).collect();
        let which = lasting::which(&found);
        let (lasting, mut found): (Modules, Modules) =
            (found.into_iter()).partition(|(m, _)| which.contains(m));
        // Their thread-local values are the library's (`link`), and their words `velt`'s.
        let defined = |s: &String| crate::dev::process_statics::defines(s);
        found.retain(|(_, f)| f.statics.iter().all(defined));
        (found, lasting)
    }
}

/// The std files of the worlds of `found`, as build-stamp entries: most of them are shared.
fn files_of(found: &Modules) -> Vec<String> {
    let mut files: Vec<String> = (found.iter())
        .flat_map(|(_, f)| f.files.iter().cloned())
        .collect();
    files.sort_unstable();
    files.dedup();
    files
}

/// Link `objects` (compiled for `target`) into the library of `key` in a process of its own
/// (`velt cache hook-library`, [`link_library`]), once per key in this host: the start that finds
/// no library goes on with the modules compiled in, as before, and does not wait for a linker (on
/// macOS also the first load of a new signed file). The process is detached (its own process
/// group, no standard input or output), so a host that exits, restarts or is killed does not stop
/// it. Under `-v` (`verbose`) it shares the host's standard error and says itself when it is done,
/// or why not ([`say_link`]): the host may be gone by then, as it is once a program that exits at
/// once has exited (#4387). A thread of the host's waits for it: once it is linked, the thread
/// opens the library, so the reload that takes it finds it open (on macOS the first open of a new
/// file checks its signature) and does not wait for that either. It takes none of the library's
/// entry points: only a check takes a library, its own key's, so a link of a std state the host
/// has left since (an edit undone while it ran) never changes what a running check calls. Under
/// `-v` the thread says whether the library opened, and a link a signal stopped, while the host
/// runs.
fn link_in_background(link: Link) {
    static STARTED: std::sync::Mutex<Vec<Key>> = std::sync::Mutex::new(Vec::new());
    let Link {
        target,
        cache,
        key,
        objects,
        thread_locals,
        words,
        name,
        verbose,
    } = link;
    // The running host links it, or did.
    if crate::dev::ahead::refuse("link std's hook library").is_err() {
        return;
    }
    {
        let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
        if started.contains(&key) {
            return;
        }
        started.push(key);
    }
    let say = move |what: &str| {
        if verbose {
            crate::style::line(format_args!("velt: {name}{what}"));
        }
    };
    let Ok(exe) = std::env::current_exe() else {
        return say(": no `velt` to link it with");
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.args([
        "cache",
        "hook-library",
        "--target",
        &target,
        "--key",
        &key.hex(),
    ])
    .args(verbose.then_some(SAY))
    .args(&objects)
    .args(&thread_locals)
    .args(&words)
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null());
    if !verbose {
        cmd.stderr(std::process::Stdio::null());
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    // Windows: a process group of its own (Ctrl-C doesn't reach it), out of the job that kills
    // `velt dev`'s programs with it (dev/job.rs, which lets them leave); where `velt` itself runs
    // in a job that lets nothing leave, the link stays in it.
    #[cfg(windows)]
    let spawned = {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        cmd.spawn().or_else(|_| {
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
            cmd.spawn()
        })
    };
    #[cfg(not(windows))]
    let spawned = cmd.spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return say(&format!(": cannot start its link: {e}")),
    };
    // Reaps it and opens what it linked; ends with the host, which the link outlives. The link
    // says how it ended, unless a signal stopped it.
    let waited = std::thread::Builder::new()
        .name("hook library".into())
        .spawn(move || match child.wait() {
            Ok(status) if status.success() => match cache.path_of(LIB_KIND, &key) {
                Some(library) => match velt_codegen_cl::open_hook_library(&library) {
                    Ok(()) => {
                        is_there(key);
                        say(" is linked and open");
                    }
                    Err(e) => say(&format!(" is linked but does not open: {e}")),
                },
                None => say(" is linked but gone from the build cache"),
            },
            Ok(status) if status.code().is_none() => say(&format!(": its link stopped ({status})")),
            Ok(_) => {}
            Err(e) => say(&format!(": {e}")),
        });
    drop(waited);
}

/// What [`link_in_background`] links and then opens.
struct Link {
    target: String,
    cache: &'static velt_build_cache::Cache,
    key: Key,
    objects: Vec<PathBuf>,
    /// The objects' thread-local values (their `tls` lines), which the library defines.
    thread_locals: Vec<String>,
    /// The words of state it defines ([`lasting::words`]).
    words: Vec<String>,
    /// What `-v` calls it.
    name: &'static str,
    /// `-v`: say how the link ended.
    verbose: bool,
}

/// Run the rest of this process (a link of [`link_library`]) after other work: `velt dev`'s
/// program and builds don't wait for it on a busy machine. The library is the same either way.
/// The niceness goes up by 10 from the host's (to at most 19), never down: lowering it would need
/// privileges.
fn lower_priority() {
    #[cfg(unix)]
    // SAFETY: changes this process's scheduling priority only; a failure leaves it as it was.
    unsafe {
        libc::nice(10);
    }
}

/// The argument of `velt cache hook-library` that makes it say how the link ended ([`say_link`]).
pub(crate) const SAY: &str = "--say";

/// How `velt cache hook-library --say` ended (`linked`), as its exit code, said on its standard
/// error, which is `velt dev`'s (the host's `-v`): "velt: std's prebuilt hook library is linked",
/// or why not. A standard error that is gone (`velt dev` ended) changes nothing: the library is
/// stored either way.
pub(crate) fn say_link(name: &str, linked: Result<(), String>) -> std::process::ExitCode {
    let line = match &linked {
        Ok(()) => " is linked".to_string(),
        Err(e) => format!(": its link failed: {}", one_line(e)),
    };
    crate::style::line(format_args!("velt: {name}{line}"));
    match linked {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::from(1),
    }
}

/// How long [`one_line`] keeps a message: with the line's start, under the 512 bytes of the
/// smallest `PIPE_BUF`, so the line is one write no other process cuts (`style::line`).
const SAID_MAX: usize = 400;

/// `why` (a linker's message and output, over several lines) as one line of at most
/// [`SAID_MAX`] bytes: its lines joined with ` | `, cut at a character boundary with `…`.
fn one_line(why: &str) -> String {
    let mut s = (why.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    if s.len() > SAID_MAX {
        let mut end = SAID_MAX - '…'.len_utf8();
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push('…');
    }
    s
}

/// `velt cache hook-library --target <target> --key <key> <objects>...`: link the library of
/// `key` from `objects` into the build cache, unless it is there. One link per key at a time: a
/// lock file beside the manifests, held while linking (a second process waits, then finds the
/// library stored). Temporary directories that links killed in the middle left are removed first.
/// The process runs at a lower priority ([`lower_priority`]): only that command calls this.
pub(crate) fn link_library(
    target: &str,
    key: &str,
    objects: &[PathBuf],
    [thread_locals, words]: [&[String]; 2],
) -> Result<(), String> {
    lower_priority();
    let key = parse_key(key).ok_or_else(|| format!("not a key: `{key}`"))?;
    let cache = crate::build_cache::cache().ok_or("the build cache is off")?;
    let root = crate::build_cache::root().ok_or("the build cache is off")?;
    let dir = velt_build_cache::hooks_dir(&root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lock_path = velt_build_cache::hook_manifest(&dir, &key).with_extension("lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    lock.lock()
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    sweep_stale_link_dirs(&std::env::temp_dir(), std::time::SystemTime::now());
    let linked = match cache.path_of(LIB_KIND, &key) {
        Some(_) => Ok(()),
        None => link(target, cache, &key, objects, [thread_locals, words]).map(drop),
    };
    // Also after a failed link: the next one makes the file again.
    drop(lock);
    let _ = std::fs::remove_file(&lock_path);
    linked
}

/// The running executable's file name (`velt.exe`), which a Windows library imports from.
fn host_exe_name() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("no `velt` to import from: {e}"))?;
    (exe.file_name().and_then(|n| n.to_str()))
        .map(str::to_string)
        .ok_or_else(|| format!("`{}`: no file name to import from", exe.display()))
}

/// The key whose `Key::hex` is `hex`.
fn parse_key(hex: &str) -> Option<Key> {
    let mut key = [0u8; 32];
    if hex.len() != 64 {
        return None;
    }
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(Key(key))
}

/// How old a link's temporary directory must be to be taken as left by a link killed in the
/// middle: far longer than any link runs.
const STALE_LINK: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Remove the temporary directories of links ([`private_dir`]) in `temp` last changed more than
/// [`STALE_LINK`] before `now`. One another user owns stays.
fn sweep_stale_link_dirs(temp: &Path, now: std::time::SystemTime) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    let prefix = format!("{PIN_PREFIX}lib-");
    for e in entries.flatten() {
        if !e
            .file_name()
            .as_encoded_bytes()
            .starts_with(prefix.as_bytes())
        {
            continue;
        }
        let changed = e.metadata().and_then(|m| m.modified());
        let stale = changed.is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > STALE_LINK));
        if stale && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Link `objects` (compiled for `target`) into the library of `key`, stored in `cache`: its path
/// there.
pub(super) fn link(
    target: &str,
    cache: &velt_build_cache::Cache,
    key: &Key,
    objects: &[PathBuf],
    [thread_locals, words]: [&[String]; 2],
) -> Result<PathBuf, String> {
    let os = velt_link::TargetOs::from_triple(target)
        .ok_or_else(|| format!("no library for `{target}`"))?;
    let name = format!(
        ".lib-{}-{}.{}",
        std::process::id(),
        key.hex(),
        velt_link::hook_library_extension(os)
    );
    // In a new directory of this user's alone (removed when `dir` goes, or swept as a stale pin
    // when a killed link leaves it): not a name others could make first.
    let dir = private_dir().ok_or("no temporary directory of its own for the link")?;
    let tmp = dir.0.join(name);
    let one = |(n, o): (usize, &PathBuf)| {
        super::super::prebuilt_pair::catching(&dir.0, &format!("object{n}"), o)
            .map_err(|e| format!("{}: {e}", o.display()))
    };
    let mut objects: Vec<PathBuf> =
        (objects.iter().enumerate().map(one)).collect::<Result<_, _>>()?;
    // The thread-local values' storage and accessors, and the words (velt_codegen_llvm `tls_library.rs`).
    if !(thread_locals.is_empty() && words.is_empty()) {
        let unit = velt_codegen_llvm::thread_locals_object(thread_locals, words, target)
            .map_err(|e| format!("its thread-local values and words: {e}"))?;
        let path = dir.0.join(match os {
            velt_link::TargetOs::Windows => "thread_locals.obj",
            _ => "thread_locals.o",
        });
        std::fs::write(&path, unit).map_err(|e| format!("{}: {e}", path.display()))?;
        objects.push(path);
    }
    let exe = match os {
        velt_link::TargetOs::Windows => host_exe_name()?,
        _ => String::new(),
    };
    let host = velt_link::HostExports {
        exe: &exe,
        data: crate::dev::host_exports::HOST_DATA,
        functions: crate::dev::host_exports::HOST_FUNCTIONS,
    };
    let linked = velt_link::link_hook_library(target, &objects, &tmp, &host);
    let stored = linked.map(|()| cache.put_file(LIB_KIND, key, &tmp));
    drop(dir);
    match stored? {
        true => cache.path_of(LIB_KIND, key),
        false => None,
    }
    .ok_or_else(|| "their library could not be stored in the build cache".into())
}

/// The thread-local values (`tls` lines) of the objects `found`, each once.
pub(super) fn thread_locals(found: &Modules) -> Vec<String> {
    let mut tls: Vec<String> = found
        .iter()
        .flat_map(|(_, f)| f.tls.iter().cloned())
        .collect();
    tls.sort_unstable();
    tls.dedup();
    tls
}

/// Both accessors of each of the thread-local values `thread_locals`, which the library defines
/// and exports whichever of them the objects call: the program may call the other.
pub(super) fn accessors(thread_locals: &[String]) -> Vec<String> {
    let mut out: Vec<String> = (thread_locals.iter())
        .filter_map(|s| velt_vir::tls::TlsCall::of_symbol(s))
        .flat_map(|c| {
            let (id, bits, init) = (c.id(), c.bits(), c.init());
            [
                velt_vir::tls::TlsCall::Get { id, bits, init }.symbol(),
                velt_vir::tls::TlsCall::Set { id, bits, init }.symbol(),
            ]
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[path = "prebuilt_lasting.rs"]
pub(crate) mod lasting;

#[cfg(test)]
mod say_tests {
    use super::{one_line, SAID_MAX};

    /// A linker's message over several lines is said on one, short enough for one write.
    #[test]
    fn a_failed_link_is_said_on_one_short_line() {
        let why = "linker `cc` failed (exit code 1)\n  ld: symbol not found\n\n  clang: error\n";
        assert_eq!(
            one_line(why),
            "linker `cc` failed (exit code 1) | ld: symbol not found | clang: error"
        );
        let long = format!("linker failed\n{}", "é".repeat(600));
        let said = one_line(&long);
        assert!(said.len() <= SAID_MAX, "{}", said.len());
        assert!(said.starts_with("linker failed | é") && said.ends_with('…'));
    }
}
