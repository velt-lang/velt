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
//! the cache or the toolchain has are linked into one library (velt_link `hook_library.rs`): one
//! link per std state and one load at each start. Its key is the objects' keys, which cover the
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

/// A JIT finder's library ([`Finder::for_jit`]).
pub(super) struct Library {
    /// Say under `-v` why there is none.
    verbose: bool,
    /// The modules whose objects the loaded library holds, once looked for.
    modules: OnceLock<Vec<(&'static str, Found)>>,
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

    /// Link (or find in the cache) and load the library of every module that qualifies (module
    /// docs), and say which modules it holds.
    pub(super) fn library(&self) -> Result<Vec<(&'static str, Found)>, String> {
        let cache = self.cache.ok_or("the build cache is off")?;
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
        let key = key.finish();
        let library = match cache.path_of(LIB_KIND, &key) {
            Some(library) => library,
            None => self.link(cache, &key, &found)?,
        };
        let symbols: Vec<String> = (found.iter())
            .flat_map(|(m, _)| prebuilt::of_module(m).map(|(_, h)| prebuilt::symbol(h)))
            .collect();
        velt_codegen_cl::load_hook_library(&library, &symbols)
            .map_err(|e| format!("their library does not load: {e}"))?;
        Ok(found)
    }

    /// Link the objects of `found` into the library of `key`, stored in `cache`: its path there.
    fn link(
        &self,
        cache: &velt_build_cache::Cache,
        key: &Key,
        found: &[(&'static str, Found)],
    ) -> Result<PathBuf, String> {
        let os = velt_link::TargetOs::from_triple(&self.target)
            .ok_or_else(|| format!("no library for `{}`", self.target))?;
        let name = format!(
            ".lib-{}-{}.{}",
            std::process::id(),
            key.hex(),
            velt_link::hook_library_extension(os)
        );
        // Beside the manifests, in the cache's own directory: not a name in a temporary
        // directory others can write to, which a link could be made to write through.
        std::fs::create_dir_all(&self.manifests).map_err(|e| e.to_string())?;
        let tmp = self.manifests.join(name);
        let objects: Vec<PathBuf> = found.iter().map(|(_, f)| f.object.clone()).collect();
        let linked = velt_link::link_hook_library(&self.target, &objects, &tmp);
        let stored = linked.map(|()| cache.put_file(LIB_KIND, key, &tmp));
        let _ = std::fs::remove_file(&tmp);
        match stored? {
            true => cache.path_of(LIB_KIND, key),
            false => None,
        }
        .ok_or_else(|| "their library could not be stored in the build cache".into())
    }
}
