//! Prebuilt hook modules under `velt dev`'s JIT (#2196): the objects a debug build of the host
//! would link, linked into one shared library that the JIT host loads; the program's code calls
//! their entry points there (velt_codegen_cl `hook_libraries.rs`), so the modules are compiled
//! into no program. The library calls the runtime inside `velt`, which exports the runtime's
//! symbols for it (veltc `build.rs`): one allocator, one set of thread-locals.
//!
//! **Which modules.** Those whose object imports no process static and keeps no thread-local
//! value (no `static` or `tls` line in its manifest): the program defines those (module docs of
//! `prebuilt`), and the loader can't resolve a symbol defined in the JIT's memory. The others
//! are compiled into the program, as before.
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
//! **Fallback.** No build cache, no linker, a link that fails or a library that doesn't load: every
//! module is a miss, compiled into the program as before, and `-v` says why. Never an error.

use std::sync::OnceLock;

use super::*;

/// The build cache's kind for hook libraries.
const LIB_KIND: &str = "stdhooklib";
/// The first part of a library's key.
const LIB_HEADER: &str = "velt prebuilt hook library 1";

/// The std files of the modules in the library loaded last: `velt dev` watches them (a host's
/// reloads keep the check that took the library, and load nothing of those modules).
static LIBRARY_FILES: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// The std files of the modules in the hook library loaded last, which the program's own files
/// don't include: an edit of one reloads `velt dev` as an edit of a loaded std file does.
pub(crate) fn library_files() -> Vec<PathBuf> {
    LIBRARY_FILES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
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
        let mut finder = Finder::new(opts, false)?;
        finder.jit = Some(Library::new(verbose));
        Some(finder)
    }

    /// The object of module `module_entry` where `library` holds it, loading the library at the
    /// first lookup.
    pub(super) fn in_library(&self, library: &Library, module_entry: &str) -> Option<Found> {
        let modules = library.modules.get_or_init(|| match self.library() {
            Ok(modules) => modules,
            Err(why) => {
                if library.verbose {
                    eprintln!("velt: std's prebuilt hook modules are compiled in: {why}");
                }
                vec![]
            }
        });
        (modules.iter())
            .find(|(m, _)| *m == module_entry)
            .map(|(_, f)| f.clone())
    }

    /// Load the library of every module that qualifies (module docs) from the cache, and say
    /// which modules it holds. One the cache lacks is linked in the background, for the checks
    /// that follow; this one compiles the modules in.
    pub(super) fn library(&self) -> Result<Modules, String> {
        let cache = self.cache.ok_or("the build cache is off")?;
        let (found, key) = self.qualifying()?;
        let Some(library) = cache.path_of(LIB_KIND, &key) else {
            let objects = found.iter().map(|(_, f)| f.object.clone()).collect();
            let verbose = self.jit.as_ref().is_some_and(|l| l.verbose);
            link_in_background(self.target.clone(), cache, key, objects, verbose);
            return Err("their library is being linked, for the next start or reload".into());
        };
        let symbols: Vec<String> = (found.iter())
            .flat_map(|(m, _)| prebuilt::of_module(m).map(|(_, h)| prebuilt::symbol(h)))
            .collect();
        velt_codegen_cl::load_hook_library(&library, &symbols)
            .map_err(|e| format!("their library does not load: {e}"))?;
        let files = (found.iter())
            .flat_map(|(_, f)| f.files.iter())
            .filter_map(|entry| Some(PathBuf::from(entry.split_once('\t')?.1)));
        *LIBRARY_FILES.lock().unwrap_or_else(|e| e.into_inner()) = files.collect();
        Ok(found)
    }

    /// The objects of the modules that qualify (module docs), and their library's key.
    pub(super) fn qualifying(&self) -> Result<(Modules, Key), String> {
        let mut modules: Vec<&'static str> = (HOOKS.iter())
            .filter(|h| h.prebuilt)
            .map(|h| h.module_entry)
            .collect();
        modules.sort_unstable();
        modules.dedup();
        let mut found = vec![];
        let mut key = KeyHasher::new();
        key.part(LIB_HEADER.as_bytes());
        for m in modules {
            let Some(f) = self
                .find(m)
                .filter(|f| f.statics.is_empty() && f.tls.is_empty())
            else {
                continue;
            };
            key.part(m.as_bytes())
                .part(&object_key(&self.lookup_key(m), &f.files).0);
            found.push((m, f));
        }
        if found.is_empty() {
            return Err("the build cache has none of their objects".into());
        }
        Ok((found, key.finish()))
    }
}

/// Link `objects` into the library of `key` in `cache` on a thread of its own, once per key in
/// this process: the start that finds no library goes on with the modules compiled in, as
/// before, and does not wait for a linker (on macOS also the first load of a new signed file).
/// Under `-v` (`verbose`) it says when the library is there, or why not.
fn link_in_background(
    target: String,
    cache: &'static velt_build_cache::Cache,
    key: Key,
    objects: Vec<PathBuf>,
    verbose: bool,
) {
    static STARTED: std::sync::Mutex<Vec<Key>> = std::sync::Mutex::new(Vec::new());
    {
        let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
        if started.contains(&key) {
            return;
        }
        started.push(key);
    }
    let link = move || {
        let linked = link(&target, cache, &key, &objects);
        if verbose {
            match linked {
                Ok(_) => eprintln!("velt: std's prebuilt hook library is linked"),
                Err(why) => eprintln!("velt: std's prebuilt hook library: {why}"),
            }
        }
    };
    let spawned = std::thread::Builder::new()
        .name("hook library".into())
        .spawn(link);
    if spawned.is_err() && verbose {
        eprintln!("velt: std's prebuilt hook library: no thread to link it on");
    }
}

/// Link `objects` (compiled for `target`) into the library of `key`, stored in `cache`: its path
/// there.
pub(super) fn link(
    target: &str,
    cache: &velt_build_cache::Cache,
    key: &Key,
    objects: &[PathBuf],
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
    let linked = velt_link::link_hook_library(target, objects, &tmp);
    let stored = linked.map(|()| cache.put_file(LIB_KIND, key, &tmp));
    drop(dir);
    match stored? {
        true => cache.path_of(LIB_KIND, key),
        false => None,
    }
    .ok_or_else(|| "their library could not be stored in the build cache".into())
}
