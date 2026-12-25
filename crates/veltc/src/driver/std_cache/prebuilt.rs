//! Prebuilt hook modules (velt_common `std_hooks/prebuilt.rs`; #1728, #2196): the objects of the
//! std modules whose `prebuilt` hooks take and return only numbers and strings, compiled once
//! with everything they reach (`prebuilt_object`) and stored in the build cache (kind
//! [`KIND`]). A build whose check meets a `hookCall` of such a hook asks [`Finder::linked`]:
//! where the object is there, sema checks the call as one of the declared function
//! `prebuilt::symbol` and never loads the module, lowering calls it as an extern, and the link
//! adds the object ([`place`]). Where it isn't, the build loads and compiles the module as it
//! would without this, so no output depends on the cache; with `VELT_STD_OBJECT_FILL` (`velt
//! cache warm`) or `VELT_PREBUILT_HOOKS=fill` it then compiles the object and stores it
//! ([`Finder::fill`]). `VELT_PREBUILT_HOOKS=0` turns prebuilt objects off. An installed toolchain
//! also carries the objects (`shipped`): where the cache has none, or is off, the build takes the
//! toolchain's, after checking it against the std sources as they are, and stores it in the cache
//! under its own key for the builds that follow.
//!
//! **Key.** Nothing about a program enters it: only numbers and strings cross, and the object is
//! compiled in a world of its own (a root that calls the hooks, with the facts of a program their
//! code reads on: `prebuilt::facts_on`, the general path, right for every program). A lookup key
//! names the compiler (`build_cache::compiler_identity`), LLVM's optimization flag, the target,
//! the CPU (a debug build's: the target's default, as for the std cache's debug objects), the std
//! root and the module. Under it, a manifest (`<cache>/warm/hooks/<lookup key>`, rewritten by each
//! fill) lists every std file the object's world loaded, as build-stamp `file` entries (hash, size
//! and time), each entry point's VIR signature, and the object's own key, which also covers those
//! files' hashes. A manifest whose files changed (a size or time that differs, then a hash) finds
//! nothing. Its `file` entries go into the program's build stamp, so a changed std file rebuilds
//! a program that linked the object.
//!
//! **Thread-local values.** The object may keep state of its module's own (`prebuilt.rs`
//! "State"): its thread-local values are the program's to define, as with any object compiled to
//! link into a program (vir.rs invariant 5), so the manifest lists their externs (`tls` lines) and
//! a build that links the object adds them to its program ([`link`]), whose unit defining
//! `velt_main` defines their storage. Where a debug build's backend has no thread-local storage
//! an object shares ([`shares_thread_locals`]: Cranelift's natively; WebAssembly's are globals
//! an object shares), an object with any is a miss, in the cache or a toolchain's.
//!
//! **Process statics.** The object imports the words of std's process statics it uses from the
//! program (`prebuilt.rs` "State"): the manifest lists them (`static` lines), and [`link`] defines
//! those the program's own code doesn't reach.
//!
//! **Held.** The manifest also lists what of the object a running program holds (`held` lines:
//! the functions whose address its code takes, the words of its own it writes): `velt dev`
//! keeps such a module compiled into its program ([`jit`]).
//!
//! **Pinned.** Once sema has called the object's entry points, the build has to link it: a build
//! that links takes the object found out of the cache's reach at once ([`pin`]: a hard link or a
//! copy in a temporary directory the build holds), so another build's garbage collection or
//! `velt clean --cache` between the check and the link cannot fail the build. An object that
//! cannot be pinned is a miss, and the build loads the module.
//!
//! **Which builds.** Executables built with the std cache on (`std_cache::wanted`, not with
//! `VELT_STD_OBJECT=0`) or for WebAssembly (the objects its builds link, `prebuilt::for_target`), and
//! `velt check` and `velt dev`'s JIT, which look the objects up as a debug build would and link
//! nothing; the JIT calls them in a shared library it loads ([`jit`]). Not a source generator host.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use velt_build_cache::{Key, KeyHasher};
use velt_common::std_hooks::{prebuilt, HOOKS};
use velt_vir::vir;

use super::Use;
use crate::driver::heap_hooks::ObjectHeap;
use crate::driver::{BuildError, BuildOptions, OutputPaths, Session};

/// The build cache's kind for prebuilt hook modules' objects.
pub(super) const KIND: &str = "stdhook";
/// The first line of a manifest; a manifest of another form finds nothing.
const MANIFEST_HEADER: &str = "velt prebuilt hook module 3";

/// A module's object as a build found it.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    /// The object: pinned for a build that links ([`pin`]), else the cache's file.
    pub object: PathBuf,
    /// Per entry point: its symbol and its VIR signature (`entry` lines of the manifest).
    pub entries: Vec<String>,
    /// The manifest's `file` entries, for the program's build stamp.
    pub files: Vec<String>,
    /// The externs of its thread-local values (`tls` lines), which the program defines.
    pub tls: Vec<String>,
    /// The symbols of the process statics it imports (`static` lines), which the program defines.
    pub statics: Vec<String>,
    /// What of it a running program holds (`held` lines): `velt dev` keeps such a module
    /// compiled into the program.
    pub held: Vec<String>,
    /// It is the toolchain's (`shipped`), found there by this build.
    pub shipped: bool,
    /// The temporary directory holding the pinned object, removed when the last copy goes.
    pub _pinned: Option<Arc<Pinned>>,
}

/// A temporary directory of a build's own holding a pinned object ([`pin`]), removed when it is
/// dropped.
#[derive(Debug)]
pub(crate) struct Pinned(PathBuf);

impl Drop for Pinned {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a build looks up, and what it found.
pub(crate) struct Finder {
    /// The build cache, `None` when it is off (the toolchain's objects are looked at still).
    cache: Option<&'static velt_build_cache::Cache>,
    /// Where the manifests are: `<cache>/warm/hooks`.
    manifests: PathBuf,
    /// Where the toolchain's objects for this build are (`shipped::dir_of`), if it has any.
    shipped: Option<PathBuf>,
    /// The lookup key's parts every module shares.
    base: KeyHasher,
    std_root: PathBuf,
    /// The target and CPU objects are compiled for.
    target: String,
    cpu: Option<String>,
    /// The build links what it finds: each object is pinned as it is found ([`pin`]).
    linking: bool,
    /// Per object (its table entry, `prebuilt::object_of`): what was found, `None` for a miss.
    seen: Mutex<HashMap<&'static str, Option<Found>>>,
    /// How the toolchain's objects are checked against their manifests in this build.
    check: super::shipped::Check,
    /// `velt dev`'s JIT: it calls the objects in the library it loads ([`jit`]).
    jit: Option<jit::Library>,
    /// The programs have std's debug checks (`driver::debug_runtime`), and load its `debug-runtime`
    /// variants: in the key and the toolchain's line.
    debug_runtime: bool,
    /// How the objects allocate: as the program does, through std's hooks or its checking
    /// allocator (`driver::heap_hooks::prebuilt_heap`).
    heap: ObjectHeap,
    /// A release build.
    release: bool,
    /// The entries of the executor's object beside its hooks ([`Finder::entry`]).
    entries: std::sync::OnceLock<std::collections::HashSet<String>>,
}

impl Finder {
    /// The finder of a build with `opts`, `None` where it uses no prebuilt objects (module docs).
    pub(crate) fn for_build(opts: &BuildOptions) -> Option<Finder> {
        // An executable as the std cache serves it; anything else is `velt check` (the driver
        // asks for no other), which looks up what a debug build would.
        Finder::new(opts, opts.emit == crate::cli::Emit::Exe)
    }

    /// [`Finder::for_build`], `linking` (pinning) what it finds or not.
    fn new(opts: &BuildOptions, linking: bool) -> Option<Finder> {
        let wasm = velt_codegen_llvm::is_wasm(&opts.target());
        let off = std::env::var("VELT_STD_OBJECT").is_ok_and(|v| v == "0");
        let wanted = match linking {
            // WebAssembly uses no std cache, but links prebuilt objects (`prebuilt::for_target`)
            // into an executable as a native build does: debug or release, with `-g` too
            // (it has no lines to step through), not for `--report numbers` or `--host`.
            true if wasm => !off && !opts.report_numbers && opts.host.is_none(),
            true => super::wanted(opts) != Use::Off,
            false => !off,
        };
        if !wanted || prebuilt_off() {
            return None;
        }
        let target = opts.target();
        // A debug build links objects for the target's default CPU, where those run (every
        // WebAssembly engine runs the target's default).
        let cpu = match opts.release && linking {
            true => opts.cpu.clone(),
            false if wasm => None,
            false if super::serve::default_cpu_runs(opts, &target) => None,
            false => return None,
        };
        let std_root = velt_loader::std_root()?;
        let cache = crate::build_cache::cache();
        let manifests = (crate::build_cache::root())
            .map(|root| root.join("warm").join("hooks"))
            .unwrap_or_default();
        let debug_runtime = crate::driver::debug_runtime();
        let heap = crate::driver::heap_hooks::prebuilt_heap(&target);
        // The toolchain's objects are for the target's default CPU, and for one kind of runtime,
        // which their manifests' compiler line says (`shipped::compiler_line`).
        let shipped = match (&cpu, std::env::current_exe()) {
            (None, Ok(exe)) => super::shipped::dir_of(&exe, &std_root, &target),
            _ => None,
        };
        if cache.is_none() && shipped.is_none() {
            return None;
        }
        let mut base = KeyHasher::new();
        base.part(MANIFEST_HEADER.as_bytes())
            .part(&crate::build_cache::compiler_identity().0)
            .part(velt_codegen_llvm::opt_flag().as_bytes())
            .part(target.as_bytes())
            .part(cpu.as_deref().unwrap_or("").as_bytes())
            .part(std_root.as_os_str().as_encoded_bytes())
            .part(&[u8::from(debug_runtime)]);
        base.part(match heap {
            ObjectHeap::Hooks => b"heap-hooks",
            ObjectHeap::Checks => b"heap-checks",
        });
        Some(Finder {
            cache,
            manifests,
            shipped,
            base,
            std_root,
            target,
            cpu,
            linking,
            seen: Mutex::default(),
            check: super::shipped::Check::new(cache),
            jit: None,
            debug_runtime,
            heap,
            release: opts.release,
            entries: Default::default(),
        })
    }

    /// Does the build link the object that serves hook `index` (`prebuilt::object_of`, looked up
    /// once per object)? Only an object for the build's target does (`prebuilt::for_target`).
    pub(crate) fn linked(&self, index: usize) -> bool {
        let h = &HOOKS[index];
        if !h.prebuilt {
            return false;
        }
        let wasm = velt_codegen_llvm::is_wasm(&self.target);
        let object = prebuilt::object_of(h.module_entry, wasm);
        // A JS host's turns are in the object for a JS host only (`prebuilt::HOST_MODULES`).
        let host_only = prebuilt::HOST_MODULES.contains(&h.module_entry);
        let js_host = super::prebuilt_object::js_host(&self.target);
        if !prebuilt::for_target(object, wasm, js_host) || host_only && !js_host {
            return false;
        }
        if object == prebuilt::EXECUTOR
            && (self.jit.is_some() || !prebuilt::executor_object(wasm, self.release))
        {
            return false;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let found = seen.entry(object).or_insert_with(|| {
            let found = match &self.jit {
                Some(library) => (self.in_library(library, object)).ok_or(None),
                None => self.find(object).map_err(Some),
            };
            if super::stats() {
                let what = match &found {
                    Ok(f) if f.shipped => "object found (shipped)".to_string(),
                    Ok(_) => "object found".to_string(),
                    Err(None) => "no object".to_string(),
                    Err(Some(why)) => format!("no object ({why})"),
                };
                crate::style::line(format_args!("velt: prebuilt hooks: {}: {what}", h.module()));
            }
            found.ok()
        });
        found.is_some()
    }

    /// Does the executor's object define the plain function of std named `name`
    /// (`velt_sema::entries`), and does it take its callers' sites? Natively only.
    pub(crate) fn entry(&self, name: &str) -> Option<bool> {
        let wasm = velt_codegen_llvm::is_wasm(&self.target);
        let (first, _) = prebuilt::of_module(prebuilt::EXECUTOR).next()?;
        if wasm || !self.linked(first) {
            return None;
        }
        // The objects it calls, which the link adds with it.
        let theirs = prebuilt::calls_objects(prebuilt::EXECUTOR, wasm);
        let there =
            |o: &&'static str| (prebuilt::of_module(o).next()).is_some_and(|(i, _)| self.linked(i));
        if !theirs.iter().all(there) {
            return None;
        }
        let symbols = self.entries.get_or_init(|| {
            let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            let found = seen.get(prebuilt::EXECUTOR).and_then(|f| f.as_ref());
            found.map_or_else(Default::default, |f| {
                (f.entries.iter())
                    .filter_map(|l| l.split(' ').next()?.strip_prefix(entries::PREFIX))
                    .map(str::to_string)
                    .collect()
            })
        });
        let own = velt_vir::mangle::mangle(name);
        match symbols.contains(&format!("{own}_LA")) {
            true => Some(true),
            false => symbols.contains(&own).then_some(false),
        }
    }

    /// The facts of a program the executor's object notes, once [`Finder::entry`] found it.
    pub(crate) fn entry_facts(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let found = seen.get(prebuilt::EXECUTOR).and_then(|f| f.as_ref());
        (found.iter())
            .flat_map(|f| {
                f.entries
                    .iter()
                    .filter_map(|l| l.strip_prefix(entries::FACT))
            })
            .map(str::to_string)
            .collect()
    }

    /// The lookup key of module `module_entry`.
    fn lookup_key(&self, module_entry: &str) -> Key {
        let mut h = self.base.clone();
        h.part(module_entry.as_bytes());
        h.finish()
    }

    fn manifest_path(&self, key: &Key) -> PathBuf {
        self.manifests.join(key.hex())
    }

    /// The object of module `module_entry`: the cache's ([`Finder::cached`]), else the
    /// toolchain's ([`Finder::shipped`]). `Err` with why the cache's is not taken.
    fn find(&self, module_entry: &str) -> Result<Found, String> {
        self.cached(module_entry)
            .or_else(|why| self.shipped(module_entry).ok_or(why))
    }

    /// The toolchain's object of module `module_entry`, when it is this compiler's and compiled
    /// from the std files as they are now (`shipped::find`). The build links the toolchain's
    /// file itself, with the cache on or off: nothing collects it, so it is not pinned, and a
    /// copy in the cache would cost a first build its writes and checks (about 15 ms of a first
    /// build that takes six objects) to save a later build nothing it measures.
    fn shipped(&self, module_entry: &str) -> Option<Found> {
        let dir = self.shipped.as_ref()?;
        let compiler = super::shipped::compiler_line(self.debug_runtime, self.heap);
        let s = super::shipped::find(
            &self.check,
            dir,
            module_entry,
            &self.std_root,
            &compiler,
            &self.target,
        )?;
        if !s.tls.is_empty() && !shares_thread_locals(&self.target) {
            return None;
        }
        Some(Found {
            object: s.object,
            entries: s.entries,
            files: s.files,
            tls: s.tls,
            statics: s.statics,
            held: s.held,
            shipped: true,
            _pinned: None,
        })
    }

    /// The object of module `module_entry` when the cache holds one for the std files as they
    /// are now, pinned where the build links; `Err` with why not, for the stats.
    fn cached(&self, module_entry: &str) -> Result<Found, String> {
        let cache = self.cache.ok_or("the build cache is off")?;
        let key = self.lookup_key(module_entry);
        let text = std::fs::read_to_string(self.manifest_path(&key))
            .map_err(|e| format!("no manifest: {e}"))?;
        let mut manifest = Manifest::parse(&text).ok_or("a manifest of another form")?;
        let mut restated = false;
        for f in &mut manifest.files {
            let now = unchanged(f, |p| self.check.stat(p)).ok_or_else(|| {
                let path = f.split_once('\t').map_or(f.as_str(), |(_, path)| path);
                format!("`{path}` changed since it was compiled")
            })?;
            if let Some(fresh) = now {
                *f = fresh;
                restated = true;
            }
        }
        // The same contents with another size and time (a checkout or a copy): recorded, so the
        // next build compares sizes and times again instead of hashing.
        if restated {
            let _ = write_atomically(&self.manifest_path(&key), &manifest.render());
        }
        // The fill recorded the object's key (`object_key`), of this lookup key and the hashes
        // and paths of the files just found unchanged: not hashed again in every build.
        let object_key = key_of_hex(&manifest.object).ok_or("a manifest of another form")?;
        if !manifest.tls.is_empty() && !shares_thread_locals(&self.target) {
            return Err("it has thread-local values, which this target doesn't share".into());
        }
        let cached =
            (cache.path_of(KIND, &object_key)).ok_or("the cache lost it, or it was damaged")?;
        let swept = self.manifests.join(SWEPT);
        let (object, pinned) = match self.linking {
            true => pin(&cached, &swept)
                .map(|(dir, object)| (object, Some(Arc::new(dir))))
                .map_err(|e| format!("it could not be pinned: {e}"))?,
            false => (cached, None),
        };
        Ok(Found {
            object,
            entries: manifest.entries,
            files: manifest.files,
            tls: manifest.tls,
            statics: manifest.statics,
            held: manifest.held,
            shipped: false,
            _pinned: pinned,
        })
    }

    /// What the build found, per module (table entry).
    pub(crate) fn found(&self) -> Vec<(&'static str, Found)> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut found: Vec<_> = (seen.iter())
            .filter_map(|(m, f)| Some((*m, f.clone()?)))
            .collect();
        found.sort_by_key(|(m, _)| *m);
        found
    }

    /// `VELT_STD_OBJECT_FILL` (`velt cache warm`) or `VELT_PREBUILT_HOOKS=fill`, where clang is
    /// there: compile the objects of the modules this build looked for and missed, and store
    /// them. Each failure is said with `VELT_STD_OBJECT_STATS`; the build goes on either way.
    /// Not for the JIT, whose misses include the modules its library leaves out ([`jit`]).
    pub(crate) fn fill(&self) {
        if self.jit.is_some() {
            return;
        }
        let asked = std::env::var("VELT_PREBUILT_HOOKS").is_ok_and(|v| v == "fill");
        let clang = || velt_codegen_llvm::find_clang().is_some();
        if !(super::serve::fill() || asked && clang()) {
            return;
        }
        let missed: Vec<&'static str> = {
            let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            let mut missed: Vec<_> = (seen.iter())
                .filter(|(_, f)| f.is_none())
                .map(|(m, _)| *m)
                .collect();
            missed.sort_unstable();
            missed
        };
        for module_entry in missed {
            if let Err(why) = self.fill_one(module_entry) {
                if super::stats() {
                    crate::style::line(format_args!(
                        "velt: prebuilt hooks: no object of `{module_entry}`: {why}"
                    ));
                }
            }
        }
    }

    fn fill_one(&self, module_entry: &str) -> Result<(), String> {
        let cache = self.cache.ok_or("the build cache is off")?;
        let cpu = self.cpu.as_deref();
        let (root, target) = (&self.std_root, &self.target);
        let built = super::prebuilt_object::build(module_entry, root, target, cpu, self.heap)?;
        let key = self.lookup_key(module_entry);
        let object_key = object_key(&key, &built.files);
        let stored = super::compile::store_kind(cache, KIND, &object_key, &built.object);
        if stored.is_none() {
            return Err("its object could not be stored".into());
        }
        let manifest = Manifest {
            object: object_key.hex(),
            entries: built.entries,
            files: built.files,
            tls: built.tls,
            statics: built.statics,
            held: built.held,
        };
        let path = self.manifest_path(&key);
        write_atomically(&path, &manifest.render()).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// The cached object `cached` taken out of the cache's reach for this build: a hard link to it
/// (a copy where the file system has none) in a temporary directory of the build's own, removed
/// with the directory. `Err` when it is gone already. The first pin of a process sweeps the
/// stale pin directories when the marker `swept` says that is due ([`sweep_due`]).
fn pin(cached: &Path, swept: &Path) -> std::io::Result<(Pinned, PathBuf)> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static SWEPT: std::sync::Once = std::sync::Once::new();
    let temp = std::env::temp_dir();
    SWEPT.call_once(|| {
        let now = std::time::SystemTime::now();
        if sweep_due(swept, now) {
            sweep_stale_pins(&temp, now);
        }
    });
    let dir = loop {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = temp.join(format!("{PIN_PREFIX}{}-{n}", std::process::id()));
        // A new directory only this user can write to, never one that is there already: left by a
        // killed process of the same id (ids come back: Linux counts to 32,768 by default), or made
        // by someone else. Then the next number.
        #[cfg(unix)]
        let created =
            std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
                .create(&dir);
        #[cfg(not(unix))]
        let created = std::fs::DirBuilder::new().create(&dir);
        match created {
            Ok(()) => break Pinned(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let to = dir.0.join("object");
    std::fs::hard_link(cached, &to).or_else(|_| std::fs::copy(cached, &to).map(drop))?;
    Ok((dir, to))
}

/// What the name of every pin directory ([`pin`]) starts with: `velt-hook-<pid>-<n>`.
const PIN_PREFIX: &str = "velt-hook-";

/// How old a pin directory has to be to be taken as left by a build that was killed: older than
/// any build runs.
const STALE_PIN: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// The marker beside the manifests whose time is the last sweep of stale pin directories.
const SWEPT: &str = "swept";

/// How often the stale pin directories are swept: listing the temporary directory, which can
/// hold thousands of entries, costs a build more than the rest of its prebuilt lookups.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Is a sweep due at `now`: the marker `swept` is missing or older than [`SWEEP_EVERY`]? A due
/// sweep renews the marker first (a marker that cannot be written sweeps at every build, as
/// before the marker).
fn sweep_due(swept: &Path, now: std::time::SystemTime) -> bool {
    let at = std::fs::metadata(swept).and_then(|m| m.modified());
    if at.is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age < SWEEP_EVERY)) {
        return false;
    }
    if let Some(dir) = swept.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::File::create(swept).and_then(|f| f.set_modified(now));
    true
}

/// Remove the pin directories in `temp` last changed more than [`STALE_PIN`] before `now`: a build
/// killed between its check and its end (`kill -9`, Ctrl-C) leaves its own, holding a hard link
/// to an object (which keeps the cache's file alive) or a copy of one. Once per process, at its
/// first pin. A directory it can't remove (another user's) stays.
fn sweep_stale_pins(temp: &Path, now: std::time::SystemTime) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        if !name.as_encoded_bytes().starts_with(PIN_PREFIX.as_bytes()) {
            continue;
        }
        let changed = e.metadata().and_then(|m| m.modified());
        let stale = changed.is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > STALE_PIN));
        if stale && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// `VELT_PREBUILT_HOOKS=0`: no prebuilt objects (every hook module loaded as before).
fn prebuilt_off() -> bool {
    std::env::var("VELT_PREBUILT_HOOKS").is_ok_and(|v| v == "0")
}

/// The object's key: the lookup key and the hashes of the files it was compiled from.
fn object_key(lookup: &Key, files: &[String]) -> Key {
    let mut h = KeyHasher::new();
    h.part(&lookup.0);
    for f in files {
        // The hash and the path, not the size and time: a copy of the same files is the same.
        if let Some((head, path)) = f.split_once('\t') {
            h.part(head.split(' ').nth(1).unwrap_or("").as_bytes());
            h.part(path.as_bytes());
        }
    }
    h.finish()
}

/// The key whose lowercase hex is `text` (`Key::hex`); `None` for anything else.
fn key_of_hex(text: &str) -> Option<Key> {
    let digits = text.as_bytes();
    if digits.len() != 64 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut key = [0u8; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = (nibble(digits[2 * i])? << 4) | nibble(digits[2 * i + 1])?;
    }
    Some(Key(key))
}

/// Is the file of stamp `file` entry `entry` as it records: `Some(None)` with the same size and
/// time (`stat`'s), `Some(Some(entry))` (its entry now) with only the same hash, `None` when it
/// changed.
fn unchanged(entry: &str, stat: impl Fn(&Path) -> Option<(u64, u128)>) -> Option<Option<String>> {
    let (head, path) = entry.split_once('\t')?;
    let mut fields = head.split(' ').skip(1);
    let (hash, size, time) = (fields.next()?, fields.next(), fields.next());
    let path = Path::new(path);
    if let (Some((n, t)), Some(size), Some(time)) = (stat(path), size, time) {
        if n.to_string() == size && t.to_string() == time {
            return Some(None);
        }
    }
    let src = std::fs::read_to_string(path).ok()?;
    (vpm::probe::content_hash(src.as_bytes()) == hash).then(|| Some(file_entry(path, &src)))
}

/// The build-stamp `file` entry of the std file at `path` holding `src`.
pub(crate) fn file_entry(path: &Path, src: &str) -> String {
    let hash = vpm::probe::content_hash(src.as_bytes());
    let stat = vpm::probe::stat(path);
    file_entry_of(
        path,
        &hash,
        stat.filter(|&(_, t)| vpm::probe::is_settled(t)),
    )
}

/// The build-stamp `file` entry of the file at `path` with contents hashing to `hash` and size
/// and time `stat`: `None` where the time was not settled (`vpm::probe::is_settled`) when its
/// contents were read, so the file is hashed when the entry is checked (it may have been written
/// again with that size and time).
pub(super) fn file_entry_of(path: &Path, hash: &str, stat: Option<(u64, u128)>) -> String {
    match stat {
        Some((size, time)) => format!("file {hash} {size} {time}\t{}", path.display()),
        None => format!("file {hash}\t{}", path.display()),
    }
}

/// Write `text` to `path` through a temporary file beside it, so a reader never sees half of it.
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// An entry point's VIR signature as a manifest's `entry` line says it: `<symbol> <params> ->
/// <result>`.
pub(super) fn entry_line(symbol: &str, params: &[vir::Ty], ret: vir::Ty) -> String {
    format!("{symbol} {params:?} -> {ret:?}")
}

/// The objects a program links ([`linked_objects`]), and what of theirs it defines: the symbols of
/// their thread-local values and of the process statics they import.
#[derive(Default)]
pub(crate) struct Linked {
    pub objects: Vec<PathBuf>,
    pub tls: Vec<String>,
    pub statics: Vec<String>,
}

/// After lowering: the objects of the prebuilt hooks `program` calls (for WebAssembly: `wasm`)
/// that `found` (what the check found) has. Each extern of a prebuilt hook must have the
/// signature its object's entry point was compiled with; anything else is a compiler bug.
pub(crate) fn linked_objects(
    program: &vir::Program,
    found: &[(&'static str, Found)],
    wasm: bool,
) -> Result<Linked, String> {
    let mut linked = Linked::default();
    let calls = |object: &str| {
        let entry = |f: &vir::Function| f.symbol.starts_with(entries::PREFIX);
        if object == prebuilt::EXECUTOR && program.funcs.iter().any(entry) {
            return true;
        }
        (prebuilt::of_object(object, wasm, true)).any(|(_, h)| {
            let symbol = prebuilt::symbol(h);
            program.externs.iter().any(|e| e.symbol == symbol)
        })
    };
    // The objects those called call themselves.
    let theirs: Vec<&str> = (found.iter())
        .filter(|(object, _)| calls(object))
        .flat_map(|(object, _)| prebuilt::calls_objects(object, wasm))
        .copied()
        .collect();
    for (module_entry, f) in found {
        let mut called = theirs.contains(module_entry) || calls(module_entry);
        // A JS host's turns too: a program calls them only on one (`prebuilt::HOST_MODULES`).
        for (_, h) in prebuilt::of_object(module_entry, wasm, true) {
            let symbol = prebuilt::symbol(h);
            let Some(e) = program.externs.iter().find(|e| e.symbol == symbol) else {
                continue;
            };
            let line = entry_line(&symbol, &e.params, e.ret);
            if !f.entries.contains(&line) {
                return Err(format!(
                    "ICE: the prebuilt hook `{}` is called as `{line}`, but its object defines {:?}",
                    h.name, f.entries
                ));
            }
            called = true;
        }
        if !called {
            continue;
        }
        linked.objects.push(f.object.clone());
        linked.tls.extend(f.tls.iter().cloned());
        linked.statics.extend(f.statics.iter().cloned());
    }
    Ok(linked)
}

/// After a check with `finder`: fill what it missed (`VELT_STD_OBJECT_FILL`), and what it found,
/// whose std files go to the build stamp's inputs `stamp`.
pub(in crate::driver) fn found(
    finder: Finder,
    stamp: &mut Vec<String>,
) -> Vec<(&'static str, Found)> {
    finder.fill();
    let found = finder.found();
    for (_, f) in &found {
        stamp.extend(f.files.iter().cloned());
    }
    found
}
/// After `program` (for `target`) is optimized: the objects of the prebuilt modules it calls
/// into, placed for the link after the std cache's own (`hook<n>.<ext>`, linked or copied as
/// those are), in `sess.std_objects`, and their thread-local values' externs and the process
/// statics they import added to `program`, which defines their storage (module docs).
pub(in crate::driver) fn link(
    sess: &mut Session,
    opts: &BuildOptions,
    target: &str,
    program: &mut vir::Program,
) -> Result<(), BuildError> {
    if sess.prebuilt.is_empty() {
        return Ok(());
    }
    let wasm = velt_codegen_llvm::is_wasm(target);
    let linked = linked_objects(program, &sess.prebuilt, wasm).map_err(BuildError::Ice)?;
    let objects = linked.objects;
    if objects.is_empty() {
        return Ok(());
    }
    if let Some(missing) = (prebuilt::calls_out())
        .map(|h| velt_vir::mangle::mangle(&h.qualified()))
        .find(|s| {
            !(program.funcs.iter()).any(|f| &f.symbol == s && f.linkage != vir::Linkage::Internal)
        })
    {
        return Err(BuildError::Ice(format!(
            "ICE: the prebuilt objects call `{missing}`, which the program does not export"
        )));
    }
    // The start-up check runs before anything knows the CPU, which the object needs.
    if let Some(f) =
        (program.funcs.iter()).find(|f| f.baseline && f.symbol.starts_with(entries::PREFIX))
    {
        return Err(BuildError::Ice(format!(
            "ICE: the start-up check of the CPU calls `{}` of a prebuilt object",
            f.symbol
        )));
    }
    define_statics(program, &linked.statics);
    define_tls(program, &linked.tls);
    let place =
        OutputPaths::new(&opts.input, opts.output.as_deref(), opts.emit, target).std_objects();
    if sess.turn.is_none() {
        sess.turn = place.lock(sess.verbose);
    }
    // No std object placed: what an earlier build left there goes.
    if sess.std_objects.is_empty() {
        place.clear();
    }
    let placed = put(&place, &objects).map_err(BuildError::Failed)?;
    sess.std_objects.extend(placed);
    if super::stats() {
        crate::style::line(format_args!(
            "velt: prebuilt hooks: {} objects linked",
            objects.len()
        ));
    }
    Ok(())
}

/// Place `objects` (pinned when found) in `place` for the link, as `hook<n>`. An `Err` is this
/// build's own output directory failing, not the cache.
fn put(place: &super::Place, objects: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    (objects.iter().enumerate())
        .map(|(n, from)| place.put_named(&format!("hook{n}"), from))
        .collect()
}

/// `velt cache warm`: compile and store the object of every module with a `prebuilt` hook that
/// the cache lacks, for a build like one with `opts` (`release` and `cpu` are what count), so a
/// hook no warm-up program calls is served too. Per module: its name, and whether it was stored
/// now (`Ok(false)`: there already) or why not.
pub(crate) fn warm(opts: &BuildOptions) -> Vec<(String, Result<bool, String>)> {
    let Some(mut finder) = Finder::for_build(opts) else {
        return vec![];
    };
    // It links nothing: nothing to pin.
    finder.linking = false;
    let wasm = velt_codegen_llvm::is_wasm(&finder.target);
    let host = super::prebuilt_object::js_host(&finder.target);
    let mut modules: Vec<&'static str> = (HOOKS.iter())
        .filter(|h| h.prebuilt)
        .map(|h| prebuilt::object_of(h.module_entry, wasm))
        .filter(|&object| prebuilt::for_target(object, wasm, host))
        .filter(|&object| {
            object != prebuilt::EXECUTOR || prebuilt::executor_object(wasm, finder.release)
        })
        .collect();
    modules.sort_unstable();
    modules.dedup();
    let each = |m: &'static str| match finder.find(m) {
        Ok(_) => Ok(false),
        Err(_) => finder.fill_one(m).map(|()| true),
    };
    modules
        .into_iter()
        .map(|m| (m.to_string(), each(m)))
        .collect()
}

pub(crate) use jit::{library_files, link_library, say_link, SAY};

#[path = "prebuilt_defines.rs"]
mod defines;
use defines::{define_statics, define_tls, shares_thread_locals};

#[path = "prebuilt_entries.rs"]
pub(super) mod entries;

#[path = "prebuilt_manifest.rs"]
mod manifest;
use manifest::Manifest;

#[path = "prebuilt_jit.rs"]
mod jit;

#[cfg(test)]
#[path = "prebuilt_tests.rs"]
mod tests;
