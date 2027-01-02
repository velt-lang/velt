//! Prebuilt hook modules' objects that come with the toolchain (#3262): what `prebuilt`'s finder
//! looks at when the build cache has no object of a module.
//!
//! A cached object is found by a key that names this machine: the compiler's identity (its
//! executable's size and time), the absolute std root, and each std file's size and time. So an
//! object cannot be copied into a user's cache, and until `velt cache warm` has run (it needs
//! clang, and does not run in CI), or with the cache off, every build compiled the module into the
//! program. A release therefore carries the objects itself:
//!
//! ```text
//! <prefix>/lib/hooks/<target>/<module entry>.o
//! <prefix>/lib/hooks/<target>/<module entry>.manifest
//! ```
//!
//! for the target's default CPU (what every debug build links, and a release build without
//! `--cpu`). The manifest names nothing of a machine: the compiler's version line, the target,
//! the entry points and thread-local values as a cached manifest lists them, and each std file
//! the object's world loaded as its content hash and its path below the std root.
//!
//! **Found** ([`find`]) by an installed `velt` only (`<prefix>/bin/velt` with `<prefix>/std` as
//! its std root: a development build has no prefix), when the manifest's version line is this
//! compiler's (marked for a debug runtime where it is one: [`compiler_line`]), its target the
//! build's, and every file's hash that of the std file as it is now.
//! The last is what keeps an object from being linked against std sources that were edited: the
//! first build hashes each of those files, and records in the build cache the sizes and times
//! that checked out, so later builds compare those alone ([`Check`]); with the cache off, every
//! build hashes. A build that starts from std's checked unit has listed all of std by then, and compares
//! one print of it instead of each file ([`Check::of_std`]).
//!
//! **Made** ([`ship`]) when a release is packaged: `velt cache hooks --out <prefix>/lib/hooks`
//! compiles every prebuilt module's object as `velt cache warm` does and writes it into the
//! target's directory there.

use std::path::{Path, PathBuf};

use velt_common::std_hooks::{prebuilt, HOOKS};

use super::prebuilt_object::Built;
use crate::driver::heap_hooks::ObjectHeap;

/// The first line of a shipped manifest; one of another form finds nothing.
const HEADER: &str = "velt shipped hook module 3";
/// Its last line: a manifest cut short (a copy or an unpack that stopped) lacks it.
const END: &str = "end";

/// A shipped object that may be linked: the object (its bytes as the manifest's hash says they
/// are), and what its manifest says, with its std files as build-stamp `file` entries of the
/// files as they are now.
#[derive(Debug)]
pub(super) struct Shipped {
    pub object: PathBuf,
    pub entries: Vec<String>,
    pub tls: Vec<String>,
    pub statics: Vec<String>,
    pub held: Vec<String>,
    pub files: Vec<String>,
}

/// What a shipped manifest holds.
#[derive(Debug, PartialEq, Eq)]
struct Manifest {
    compiler: String,
    target: String,
    /// The object's content hash: a damaged object (cut short, emptied, replaced) is no match.
    object: String,
    entries: Vec<String>,
    tls: Vec<String>,
    statics: Vec<String>,
    held: Vec<String>,
    /// Per std file: its content hash and its path below the std root, `/`-separated.
    files: Vec<(String, String)>,
}

impl Manifest {
    fn parse(text: &str) -> Option<Manifest> {
        // Every object's world loads std files: a manifest that lists none would vouch for the
        // object against nothing.
        Manifest::read(text, true).filter(|m| !m.files.is_empty())
    }

    /// The manifest `text`, without its `files`, the last of it, unless they are asked for.
    fn read(text: &str, with_files: bool) -> Option<Manifest> {
        // Whole: the end marker is its last line.
        let text = text.strip_suffix(&format!("\n{END}\n"))?;
        let mut lines = text.lines();
        if lines.next()? != HEADER {
            return None;
        }
        let compiler = lines.next()?.strip_prefix("compiler ")?.to_string();
        let target = lines.next()?.strip_prefix("target ")?.to_string();
        let object = lines.next()?.strip_prefix("object ")?.to_string();
        let (mut entries, mut tls, mut statics, mut files) = (vec![], vec![], vec![], vec![]);
        let mut held = vec![];
        for line in lines {
            if let Some(e) = line.strip_prefix("entry ") {
                entries.push(e.to_string());
            } else if let Some(t) = line.strip_prefix("tls ") {
                velt_vir::tls::TlsCall::of_symbol(t)?;
                tls.push(t.to_string());
            } else if let Some(t) = line.strip_prefix("static ") {
                velt_common::std_hooks::prebuilt::of_static_symbol(t)
                    .map(|_| ())
                    .or_else(|| super::prebuilt::entries::word_of(t).map(|_| ()))?;
                statics.push(t.to_string());
            } else if let Some(f) = line.strip_prefix("held ") {
                held.push(f.to_string());
            } else if !with_files && line.starts_with("file ") {
                break;
            } else {
                let (hash, path) = line.strip_prefix("file ")?.split_once('\t')?;
                files.push((hash.to_string(), path.to_string()));
            }
        }
        Some(Manifest {
            compiler,
            target,
            object,
            entries,
            tls,
            statics,
            held,
            files,
        })
    }

    fn render(&self) -> String {
        let mut s = format!(
            "{HEADER}\ncompiler {}\ntarget {}\nobject {}\n",
            self.compiler, self.target, self.object
        );
        for e in &self.entries {
            s.push_str(&format!("entry {e}\n"));
        }
        for t in &self.tls {
            s.push_str(&format!("tls {t}\n"));
        }
        for t in &self.statics {
            s.push_str(&format!("static {t}\n"));
        }
        for f in &self.held {
            s.push_str(&format!("held {f}\n"));
        }
        for (hash, path) in &self.files {
            s.push_str(&format!("file {hash}\t{path}\n"));
        }
        s.push_str(END);
        s.push('\n');
        s
    }
}

/// Where an installed `velt` at `exe` with the std root `std_root` keeps the shipped objects for
/// `target`: `<prefix>/lib/hooks/<target>`, when `exe` is `<prefix>/bin/velt` and `std_root` is
/// `<prefix>/std`. `None` for anything else: a development build, a std root given by
/// `$VELT_STD`, a toolchain without the directory.
pub(super) fn dir_of(exe: &Path, std_root: &Path, target: &str) -> Option<PathBuf> {
    let dir = lib_of(exe, std_root)?.join("hooks").join(target);
    dir.is_dir().then_some(dir)
}

/// `<prefix>/lib` of the installed `velt` at `exe`, whose std is at `std_root` (as [`dir_of`]).
pub(super) fn lib_of(exe: &Path, std_root: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    let prefix = bin.parent()?;
    if prefix.join("std") != std_root {
        return None;
    }
    Some(prefix.join("lib"))
}

/// The shipped object of module `module_entry` in `dir`, when it is this compiler's (version
/// line `compiler`), for `target`, and compiled from the std files under `std_root` as they are
/// now (module docs).
pub(super) fn find(
    check: &Check,
    dir: &Path,
    module_entry: &str,
    std_root: &Path,
    compiler: &str,
    target: &str,
) -> Option<Shipped> {
    let object = dir.join(format!("{module_entry}.o"));
    let path = dir.join(format!("{module_entry}.manifest"));
    // Before the manifest is read: of what is read below, or of an older one, which is no match later.
    let state = check.by_print(std_root, &path, &object);
    let known = state.as_ref().is_some_and(|s| s.known);
    let text = std::fs::read_to_string(&path).ok()?;
    let manifest = match known {
        true => Manifest::read(&text, false)?,
        false => Manifest::parse(&text)?,
    };
    if manifest.compiler != compiler || manifest.target != target {
        return None;
    }
    // The object as it was written (anything else is not linked), from these std files. Where std's print
    // says so, the build stamp has that print for all of std.
    let files = match known {
        true => vec![],
        false => check.files(
            &path,
            &text,
            &object,
            &manifest.object,
            std_root,
            &manifest.files,
        )?,
    };
    if let Some(state) = state.filter(|s| !s.known) {
        check.checked_out(state);
    }
    Some(Shipped {
        object,
        entries: manifest.entries,
        tls: manifest.tls,
        statics: manifest.statics,
        held: manifest.held,
        files,
    })
}

/// The file `rel` (a manifest's `/`-separated path) below `std_root`: `None` for a path that is
/// not plainly below it (absolute, or with a `..`), which no manifest this compiler wrote has.
pub(crate) fn below(std_root: &Path, rel: &str) -> Option<PathBuf> {
    let mut path = std_root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':']) {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// Write module `module_entry`'s object `built` (compiled from the std at `std_root` for
/// `target`) and its manifest into `dir`, as [`find`] reads them.
pub(super) fn write(
    dir: &Path,
    module_entry: &str,
    built: &Built,
    std_root: &Path,
    compiler: &str,
    target: &str,
) -> Result<(), String> {
    let mut files = vec![];
    for entry in &built.files {
        files.push(relative(entry, std_root)?);
    }
    let manifest = Manifest {
        compiler: compiler.to_string(),
        target: target.to_string(),
        object: vpm::probe::content_hash(&built.object),
        entries: built.entries.clone(),
        tls: built.tls.clone(),
        statics: built.statics.clone(),
        held: built.held.clone(),
        files,
    };
    let said = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(dir).map_err(|e| said(dir, e))?;
    let object = dir.join(format!("{module_entry}.o"));
    std::fs::write(&object, &built.object).map_err(|e| said(&object, e))?;
    let path = dir.join(format!("{module_entry}.manifest"));
    std::fs::write(&path, manifest.render()).map_err(|e| said(&path, e))
}

/// A build-stamp `file` entry (`file <hash> <size> <time>\t<path>`) as a shipped manifest's:
/// the hash and the path below `std_root`, `/`-separated. An error for a file outside it.
pub(crate) fn relative(entry: &str, std_root: &Path) -> Result<(String, String), String> {
    let bad = || format!("not a file entry: `{entry}`");
    let (head, path) = entry.split_once('\t').ok_or_else(bad)?;
    let hash = head.split(' ').nth(1).ok_or_else(bad)?;
    let rel = Path::new(path)
        .strip_prefix(std_root)
        .map_err(|_| format!("`{path}` is not below the std root {}", std_root.display()))?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Ok((hash.to_string(), parts.join("/")))
}

/// `velt cache hooks --out <hooks>`: compile every object of `prebuilt` hooks that builds for
/// `target` link (`prebuilt::for_target`),
/// from the std this `velt` finds, for `target`'s default CPU, and write each with its manifest
/// into `<hooks>/<target>`, as a toolchain carries them in `lib/hooks`. Per module: its name, and
/// why it failed if it did. The build cache is neither read nor written.
pub(crate) fn ship(hooks: &Path, target: &str) -> Vec<(String, Result<(), String>)> {
    let dir = &hooks.join(target);
    // Not the test module of prebuilt hooks (std/lang/hooks/prebuilt_probe.velt: no std code
    // calls it, so no program would link its object).
    let wasm = velt_codegen_llvm::is_wasm(target);
    let host = js_host(target);
    let mut modules: Vec<&'static str> = (HOOKS.iter())
        .filter(|h| h.prebuilt && h.module_entry != "lang_hooks_prebuilt_probe")
        .map(|h| prebuilt::object_of(h.module_entry, wasm))
        .filter(|&object| prebuilt::for_target(object, wasm, host))
        .collect();
    modules.sort_unstable();
    modules.dedup();
    let heap = crate::driver::heap_hooks::prebuilt_heap(target);
    let debug_runtime = crate::driver::debug_runtime();
    let each = |m: &'static str| -> Result<(), String> {
        let std_root = velt_loader::std_root().ok_or("no std root")?;
        let built = super::prebuilt_object::build(m, &std_root, target, None, heap)?;
        let compiler = compiler_line(debug_runtime, heap);
        write(dir, m, &built, &std_root, &compiler, target)
    };
    modules
        .into_iter()
        .map(|m| (m.to_string(), each(m)))
        .collect()
}

/// The `compiler` line of the generator host's manifest (velt/generate `shipped`): a release
/// runtime's with no heap marker, as the host is an executable linking the runtime it was built
/// with, not a hook object.
pub(crate) fn host_compiler_line() -> String {
    crate::commands::version::version_line()
}

/// The `compiler` line of a manifest of objects made for a build that links a debug runtime or
/// not (`driver::debug_runtime`), allocating as `heap` says (`heap_hooks::prebuilt_heap`): the
/// version line, marked for a debug runtime, whose builds load std's `debug-runtime` variants,
/// and for objects that allocate through std's hooks or through its checking allocator. A build
/// takes only objects made for its kind of runtime and allocator.
pub(super) fn compiler_line(debug_runtime: bool, heap: ObjectHeap) -> String {
    let mut line = crate::commands::version::version_line();
    if debug_runtime {
        line.push_str(" (debug-runtime)");
    }
    line.push_str(match heap {
        ObjectHeap::Hooks => " (heap-hooks)",
        ObjectHeap::Checks => " (heap-checks)",
    });
    line
}

/// The build cache's kind of [`Check`] records.
const CHECKED_KIND: &str = "shipped-checked";
/// The first part of a record's key.
const CHECKED_HEADER: &str = "velt shipped artifact checked 1";
/// The same of a record by std's print.
const PRINT_HEADER: &str = "velt shipped artifact by print 1";

/// How a build checks the toolchain's shipped artifacts (hook objects, the generator host)
/// against their manifests: the artifact's bytes and every std file it lists must hash as the
/// manifest says.
///
/// - Hashing reads every listed file (a hook module's manifest lists about 200, the generator
///   host's about 420): about 5 ms of a first build per kind of artifact. So once a manifest
///   has checked out, the build cache records the size and time the artifact and each file had
///   then, under the manifest's path and text; a later build (another process) that finds them
///   all unchanged takes the manifest's hashes without reading a file, as the cache's own hook
///   objects are found by sizes and times (`prebuilt::Finder`). Only when every one of those
///   times is settled (`vpm::probe::is_settled`) before the files are read: a file written just
///   now may be written again with the same size in the same tick. With the cache off, every
///   build hashes.
/// - Each file is looked at (`stat`) once per build, however many manifests list it: a long
///   running process (`velt dev`, the language server) makes a new `Check` per build, so an
///   edit between builds is seen.
/// - With a print of all of std's files ([`Check::of_std`]) a second record, under the manifest's path,
///   says with which print, and which sizes and times of the manifest and the artifact, that one checked
///   out. A build that finds these looks at no std file. Any other print, size or time, or a record that
///   is missing, takes the way above. It is written once the build's objects are looked up, and only if
///   std's print is the same still: no file was changed between the listing and the hashing.
pub(crate) struct Check {
    cache: Option<&'static velt_build_cache::Cache>,
    /// Std's root and the print of its files, and the records to write with it.
    print: Option<(PathBuf, String)>,
    pending: std::sync::Mutex<Vec<ByPrint>>,
    /// The size and time of each file looked at in this build, `None` for one that is missing.
    stats: std::sync::Mutex<std::collections::HashMap<PathBuf, Option<(u64, u128)>>>,
    /// Each listed std file as this build found it, by the std root and its path below it: the
    /// manifests a build checks list mostly the same files (15 of them, 4,494 files, 750 of them
    /// different, for a program that reads a file).
    listed: std::sync::Mutex<std::collections::HashMap<PathBuf, Listed>>,
}

/// The std files of one root, by their paths below it.
type Listed = std::collections::HashMap<String, StdFile>;

/// A std file a manifest lists, as a build found it.
struct StdFile {
    path: PathBuf,
    stat: (u64, u128),
    /// `stat` where its time was settled when the file was looked at (`vpm::probe::is_settled`),
    /// which is before anything of it is read.
    settled: Option<(u64, u128)>,
    /// Its line in a record of what checked out.
    line: String,
    /// The content hash a manifest gave it, and its build-stamp entry with that hash.
    entry: (String, String),
}

/// What a record by std's print says, or is to say, of a manifest and its artifact.
struct ByPrint {
    key: velt_build_cache::Key,
    record: String,
    /// The cache has it.
    known: bool,
}

impl StdFile {
    fn look(check: &Check, std_root: &Path, rel: &str, hash: &str) -> Option<StdFile> {
        #[cfg(test)]
        tests::LOOKED.with(|n| n.set(n.get() + 1));
        let path = below(std_root, rel)?;
        let stat = check.stat(&path)?;
        let settled = Some(stat).filter(|&(_, t)| vpm::probe::is_settled(t));
        let entry = super::prebuilt::file_entry_of(&path, hash, settled);
        Some(StdFile {
            path,
            stat,
            settled,
            line: format!("{} {}\n", stat.0, stat.1),
            entry: (hash.to_string(), entry),
        })
    }

    /// Its build-stamp entry with contents that hash to `hash`.
    fn entry(&self, hash: &str) -> String {
        match self.entry.0 == hash {
            true => self.entry.1.clone(),
            false => super::prebuilt::file_entry_of(&self.path, hash, self.settled),
        }
    }
}

impl Check {
    /// A build's check, recording what checked out in `cache`.
    pub(crate) fn new(cache: Option<&'static velt_build_cache::Cache>) -> Check {
        Check {
            cache,
            print: None,
            pending: Default::default(),
            stats: Default::default(),
            listed: Default::default(),
        }
    }

    /// The build has all files of std below `root` as they have the print `print`
    /// (`all_std::StdFiles::print`), and its stamp says so.
    pub(crate) fn of_std(&mut self, root: &Path, print: &str) {
        self.print = Some((root.to_path_buf(), print.to_string()));
    }

    /// The state of `manifest` and its `artifact` beside std's print, where that tells anything: with a
    /// print, a cache, and both files' times settled.
    fn by_print(&self, std_root: &Path, manifest: &Path, artifact: &Path) -> Option<ByPrint> {
        let (_, print) = self.print.as_ref().filter(|(root, _)| root == std_root)?;
        let settled = |p| vpm::probe::stat(p).filter(|&(_, t)| vpm::probe::is_settled(t));
        let (of_manifest, of_artifact) = (settled(manifest)?, settled(artifact)?);
        let mut key = velt_build_cache::Key::of(&[
            PRINT_HEADER.as_bytes(),
            manifest.as_os_str().as_encoded_bytes(),
            std_root.as_os_str().as_encoded_bytes(),
        ]);
        // In one shard, as the records of files are.
        key.0[0] = 0;
        let record = format!(
            "{print} {} {} {} {}\n",
            of_manifest.0, of_manifest.1, of_artifact.0, of_artifact.1
        );
        let kept = self.cache?.get_key(CHECKED_KIND, &key);
        let known = kept.as_deref() == Some(record.as_bytes());
        Some(ByPrint { key, record, known })
    }

    /// The artifact of `state` checked out file by file.
    fn checked_out(&self, state: ByPrint) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push(state);
        }
    }

    /// Writes what checked out, for the next build's print, once this build has looked up all it links.
    pub(crate) fn keep(&self) {
        let pending = (self.pending.lock()).map_or(vec![], |mut p| std::mem::take(&mut *p));
        let (Some(cache), Some((root, print))) = (self.cache, &self.print) else {
            return;
        };
        if pending.is_empty() || crate::driver::all_std::std_print(root).as_ref() != Some(print) {
            return;
        }
        for state in pending {
            cache.replace_key(CHECKED_KIND, &state.key, state.record.as_bytes());
        }
    }

    /// The size and time of the file at `path`, looked at once per build: the manifests of the
    /// modules a build looks up list most std files many times (the core's, in every module's).
    pub(crate) fn stat(&self, path: &Path) -> Option<(u64, u128)> {
        let mut stats = self.stats.lock().ok()?;
        *(stats.entry(path.to_path_buf())).or_insert_with(|| vpm::probe::stat(path))
    }

    /// The build-stamp `file` entries of the std files `files` (a manifest's hashes and paths
    /// below `std_root`) as they are now, when `artifact` hashes to `artifact_hash` and each file
    /// to its hash; `None` otherwise. `manifest` and `text` are the manifest's path and contents.
    pub(crate) fn files(
        &self,
        manifest: &Path,
        text: &str,
        artifact: &Path,
        artifact_hash: &str,
        std_root: &Path,
        files: &[(String, String)],
    ) -> Option<Vec<String>> {
        let (size, time) = vpm::probe::stat(artifact)?;
        let mut listed = self.listed.lock().ok()?;
        if !listed.contains_key(std_root) {
            listed.insert(std_root.to_path_buf(), Listed::new());
        }
        let listed = listed.get_mut(std_root)?;
        for (hash, rel) in files {
            if !listed.contains_key(rel) {
                listed.insert(rel.clone(), StdFile::look(self, std_root, rel, hash)?);
            }
        }
        let found = (files.iter())
            .map(|(_, rel)| listed.get(rel))
            .collect::<Option<Vec<&StdFile>>>()?;
        let mut record = format!("{size} {time}\n");
        for f in &found {
            record.push_str(&f.line);
        }
        let mut key = velt_build_cache::Key::of(&[
            CHECKED_HEADER.as_bytes(),
            manifest.as_os_str().as_encoded_bytes(),
            text.as_bytes(),
            std_root.as_os_str().as_encoded_bytes(),
        ]);
        // Every record in one of the kind's shards (picked by the key's first byte): a build
        // reads one index and writes one pack, however many manifests it checks.
        key.0[0] = 0;
        let cache = self.cache;
        // Decided before anything is read: whether the size and time of each file tell that it
        // is still what is read below.
        let settled = vpm::probe::is_settled(time) && found.iter().all(|f| f.settled.is_some());
        let recorded = cache.and_then(|c| c.get_key(CHECKED_KIND, &key));
        if recorded.as_deref() != Some(record.as_bytes()) {
            #[cfg(test)]
            tests::HASHED.with(|n| n.set(n.get() + 1));
            if hash_of(artifact, size, time)? != artifact_hash {
                return None;
            }
            for ((hash, _), f) in files.iter().zip(&found) {
                if hash_of(&f.path, f.stat.0, f.stat.1)? != *hash {
                    return None;
                }
            }
            // A first record is written with the build's other entries (`Cache::batch`); one
            // of other sizes and times (an install copied again, a file touched) is replaced.
            match (cache, recorded) {
                _ if !settled => {}
                (Some(c), None) => {
                    c.put_key(CHECKED_KIND, &key, record.as_bytes());
                }
                (Some(c), Some(_)) => {
                    c.replace_key(CHECKED_KIND, &key, record.as_bytes());
                }
                (None, _) => {}
            }
        }
        let entries = files.iter().zip(&found);
        Some(entries.map(|((hash, _), f)| f.entry(hash)).collect())
    }
}

/// The content hash of the file at `path`, whose size and time are `size` and `time`; remembered
/// for the process by those, as a build that finds no [`Check`] record hashes the same std
/// files for each manifest that lists them. A time not settled before the read is not remembered
/// by: the file may be written again with that size and time.
fn hash_of(path: &Path, size: u64, time: u128) -> Option<String> {
    type Seen = std::collections::HashMap<std::path::PathBuf, (u64, u128, String)>;
    static SEEN: std::sync::LazyLock<std::sync::Mutex<Seen>> =
        std::sync::LazyLock::new(Default::default);
    let known = (SEEN.lock().ok()?.get(path))
        .filter(|(s, t, _)| (*s, *t) == (size, time))
        .map(|(_, _, h)| h.clone());
    if known.is_some() {
        return known;
    }
    // A std file the build's load read (or served from the std snapshot), with this size and
    // time: its hash as the build stamp notes it, not read again.
    if let Some(h) = vpm::probe::noted_hash(path, (size, time)) {
        return Some(h);
    }
    let settled = vpm::probe::is_settled(time);
    let h = vpm::probe::content_hash(&std::fs::read(path).ok()?);
    if settled {
        (SEEN.lock().ok()?).insert(path.to_path_buf(), (size, time, h.clone()));
    }
    Some(h)
}

/// Is `target` a JS host's (wasm32-unknown-unknown), whose executor's object also serves the
/// turns the host drives (`prebuilt::HOST_MODULES`)?
pub(super) fn js_host(target: &str) -> bool {
    matches!(
        target.trim(),
        "wasm32-unknown-unknown" | "wasm32-unknown-unknown-threads"
    )
}

#[cfg(test)]
#[path = "shipped_tests.rs"]
mod tests;
