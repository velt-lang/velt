//! Building a package's C `sources` into a bundle (docs/internals/design/c-ffi.md "Where
//! libraries come from"): the pinned `zig cc` compiles each library for the target, from any
//! machine, into the static library release builds link and the shared library debug builds and
//! `velt dev` use. The same sources, on any machine and in any directory, give the same bytes:
//! fixed flags, paths relative to the package, no debug information, no timestamps. So a registry
//! or a CI can rebuild a bundle and compare its checksum.
//!
//! A bundle is reused while its key is the same ([`key`]): the file `<out>.key` beside it says what
//! it was built from, and zig runs again only when that changes. A Rust `crate` library goes into
//! the same bundle, built by cargo ([`super::crate_build`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use velt_toolchain::zig;

use crate::manifest::{CLibraryConfig, Manifest, C_SOURCES_DIR};
use crate::native::{
    c_library_files, c_library_name, together, CLibraryFiles, NativeLib, NativeMeta, NativeOrigin,
    META_FILE,
};

mod apple_sdk;
mod kept;
mod runs;
mod system_names;
pub use kept::Kept;
pub use runs::{leave_cores, Stop};

/// What every source is compiled with. A change here rebuilds every library ([`key`]).
///
/// One build serves debug and release programs alike, so it is optimized. `-fPIC` because it goes
/// into shared libraries and position-independent executables. No sanitizer, whatever zig's default
/// for the mode: a trap in a library that relies on what UBSan flags is no use, and a system
/// library's build has none. `-w`: warnings in a library are its author's, not the user's.
const CFLAGS: &[&str] = &[
    "-O2",
    "-g0",
    "-fPIC",
    "-ffunction-sections",
    "-fdata-sections",
    "-fno-sanitize=undefined",
    "-w",
    "-I.",
];

/// What a shared library is linked with ([`key`] has it for the targets that got it last). zig links
/// parts of glibc (`stat`) and of its own runtime (a division of complex numbers) into it, with debug
/// information that names directories of this machine, whatever [`CFLAGS`] say. zig drops that only
/// with every name that isn't exported, so a debugger has no name for a `static` function of a
/// shared library; the static library, which release builds link, has them.
const STRIP: &str = "-s";

/// The toolchain's header for native code that completes a `Completion<R>` (#2187 step 6).
pub const VELT_H: &str = "velt.h";

/// What to build.
pub struct CBuildRequest<'a> {
    /// Package root (contains package.velt and `native/`).
    pub root: &'a Path,
    /// Its manifest (with `sources` libraries).
    pub manifest: &'a Manifest,
    /// Target triple.
    pub target: &'a str,
    /// The bundle directory to write (replaced).
    pub out: &'a Path,
    /// How the result is recorded in the library's [`NativeLib`].
    pub origin: NativeOrigin,
    /// The toolchain's directory of `velt.h` (std/ffi/include), which sources include as
    /// `<velt.h>` to complete a `Completion<R>` (#2187 step 6); `None` where there is none.
    pub velt_h: Option<&'a Path>,
    /// Told when the libraries are compiled, which can take a while: not when they are current.
    pub compiling: &'a dyn Fn(),
    /// Told after that when zig's cache has no C runtime of the target yet, which the first link
    /// for it builds: minutes for Windows (#6856).
    pub first_for_target: &'a dyn Fn(),
    /// Told of a crate's library whose DLL needs DLLs of Visual C++'s redistributable, which a Windows
    /// without it lacks, and of those.
    pub needs_redistributable: &'a dyn Fn(&str, &[String]),
    /// Ends the build where somebody else may: it fails then.
    pub stop: &'a Stop,
    /// The bundles built in other directories, to take this one from ([`kept`]); `None` for one that is to
    /// be built here, to publish it say, also where one that was taken lies already.
    pub kept: Option<&'a dyn Kept>,
}

/// The bundle of `req`: the one at `req.out` when its key is current, else built. One process at
/// a time checks and writes it.
pub fn build(req: CBuildRequest) -> Result<NativeLib, String> {
    let name = &req.manifest.package.name;
    if req.manifest.c_source_libraries(req.target).next().is_none() {
        return Err(format!(
            "package `{name}` has no C for {}: none of its libraries has `sources` or `platforms` for it",
            req.target
        ));
    }
    let _lock = lock_bundle(req.out)?;
    let key_file = req.out.with_extension("key");
    let key = current_key(&req, &|path| std::fs::read(path))?;
    let recorded = std::fs::read_to_string(&key_file).unwrap_or_default();
    // One taken from the cache is none that this request built here from these sources, where it is to be.
    if recorded == key || req.kept.is_some() && recorded == kept::taken(&key) {
        if let Ok(lib) = NativeLib::open(req.out, req.origin.clone()) {
            return Ok(lib);
        }
    }
    // Its own name: a compiler of a process that was ended may still write to that one's.
    let tmp = (req.out).with_extension(format!("tmp-{}", std::process::id()));
    clean_left(req.out)?;
    let place = |req: CBuildRequest, key: &str| {
        clean(req.out)?;
        std::fs::rename(&tmp, req.out)
            .map_err(|e| format!("cannot write `{}`: {e}", req.out.display()))?;
        // Best effort: without it the next build runs zig again.
        let _ = std::fs::write(&key_file, key);
        NativeLib::open(req.out, req.origin)
    };
    if kept::take(&req, &key, &tmp) {
        return place(req, &kept::taken(&key));
    }
    (req.compiling)();
    let home = crate::locations::velt_home()?;
    let zig = zig::zig(&home)?;
    let cache = home.join("cache").join("zig").join("build-cache");
    let zig_target = zig::build_target(req.target).ok_or_else(|| {
        format!(
            "package `{name}`'s C sources can't be built for {}: zig has no such target",
            req.target
        )
    })?;
    let linked = compiles_c(req.manifest, req.target).then(|| linked_mark(&cache, zig_target));
    if linked.as_ref().is_some_and(|mark| !mark.exists()) {
        (req.first_for_target)();
    }
    let built = (|| {
        let tool = Tool {
            zig: &zig,
            cache: &cache,
            target: zig_target,
            velt_h: req.velt_h,
            stop: req.stop,
        };
        let c = build_libraries(&req, &tool, &tmp).map_err(|(lib, e)| match lib {
            Some(lib) => format!("package `{name}`, C library `{lib}`: {e}"),
            None => format!("package `{name}`: {e}"),
        })?;
        let meta = NativeMeta {
            package: name.clone(),
            version: req.manifest.package.version.clone(),
            target: req.target.to_string(),
            abi: 0,
            exports: std::collections::BTreeMap::new(),
            c,
        };
        crate::json_file::write_atomic(&tmp.join(META_FILE), &meta.to_json())
    })();
    if let Err(e) = built {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    // Best effort: without it the next build says that it is the first again.
    if let Some(mark) = linked {
        let _ = std::fs::create_dir_all(&cache).and_then(|()| std::fs::write(mark, ""));
    }
    kept::keep(&req, &key, &tmp);
    place(req, &key)
}

/// Whether zig compiles a library of the package: cargo builds a crate's, without zig's C runtime.
fn compiles_c(manifest: &Manifest, target: &str) -> bool {
    (manifest.c_source_libraries(target)).any(|(_, library)| library.crate_dir.is_none())
}

/// The file in zig's `cache` that says that this zig linked for `zig_target` with it, so the target's
/// C runtime is there. It goes when the cache does.
fn linked_mark(cache: &Path, zig_target: &str) -> PathBuf {
    cache.join(format!("velt-linked-{}-{zig_target}", zig::VERSION))
}

fn clean(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("cannot clean `{}`: {e}", dir.display()))
        }
        _ => Ok(()),
    }
}

/// Removes what builds of `out` that were ended have left. Under its lock: none is being built.
fn clean_left(out: &Path) -> Result<(), String> {
    let prefix = out.with_extension("tmp");
    let (Some(dir), Some(prefix)) = (out.parent(), prefix.file_name()) else {
        return Ok(());
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if (name.to_string_lossy()).starts_with(&*prefix.to_string_lossy()) {
            clean(&entry.path())?;
        }
    }
    Ok(())
}

/// The [`key`] of `req` now. Beside the bundle's is kept what it was made of with each file's state
/// (its size and times, [`crate::file_state`]) for its contents: while that is the same, the files
/// (sqlite's are 10 MB, asked for by every build, one with nothing changed too) aren't read again.
fn current_key(
    req: &CBuildRequest,
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<String, String> {
    let of_states = || {
        key(req, &|path| {
            let state = crate::file_state::of(path);
            state.map(String::into_bytes).ok_or_else(String::new)
        })
        .ok()
    };
    let states_file = req.out.with_extension("states");
    let states = of_states();
    let known = std::fs::read_to_string(&states_file).unwrap_or_default();
    if let (Some(states), Some((of, key))) = (&states, known.trim_end().split_once(' ')) {
        if of == states && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(key.to_string());
        }
    }
    let found = contents_key(req, read)?;
    // Not of files that changed while they were read. Not written: they are read again next time.
    if let Some(states) = states.filter(|s| of_states().as_ref() == Some(s)) {
        if let Some(dir) = states_file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::json_file::write_atomic(&states_file, &format!("{states} {found}\n"));
    }
    Ok(found)
}

/// The [`key`] of the files' contents.
fn contents_key(
    req: &CBuildRequest,
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<String, String> {
    key(req, &|path| {
        read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))
    })
}

/// A hash of everything a bundle is built from: this build's flags and zig's version, the target,
/// the package's name and version, each library's name, sources, definitions, crate, include
/// directories and links for the target, and every file under `native/`, whichever of them the
/// sources include, as `read` gives it; for each crate, the versions of cargo and rustc that build it.
fn key(
    req: &CBuildRequest,
    read: &dyn Fn(&Path) -> Result<Vec<u8>, String>,
) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut add = |bytes: &[u8]| {
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    add(zig::VERSION.as_bytes());
    add(CFLAGS.join(" ").as_bytes());
    // Windows' always had it, and a crate's library is cargo's to link.
    if !req.target.contains("windows") && compiles_c(req.manifest, req.target) {
        add(STRIP.as_bytes());
    }
    // Only for several, so the key of a package with one library stays what it was.
    if req.manifest.c_source_libraries(req.target).count() > 1 {
        add(b"linked together");
    }
    add(req.target.as_bytes());
    add(req.manifest.package.name.as_bytes());
    add(req.manifest.package.version.as_bytes());
    for (lib, library) in req.manifest.c_source_libraries(req.target) {
        let config = library.for_target(req.target);
        add(lib.as_bytes());
        for source in &config.sources {
            add(source.as_bytes());
        }
        for (name, value) in &config.defines {
            add(name.as_bytes());
            add(value.as_bytes());
        }
        // Only for a crate's library, so a C library's key stays what it was.
        if let Some(dir) = &config.crate_dir {
            add(b"crate");
            add(dir.as_bytes());
            add(super::crate_build::tool_versions(&req.root.join(dir), req.target)?.as_bytes());
        }
        // Only when there are some, so the key of a library without them stays what it was.
        if !config.includes.is_empty() {
            add(b"includes");
            for dir in &config.includes {
                add(dir.as_bytes());
            }
        }
        let links = library.links_for(req.target);
        if !links.is_empty() {
            add(b"links");
            for link in &links {
                add(link.as_bytes());
            }
        }
        if apple_sdk::needed(req.target, &config, &links) {
            let name = &req.manifest.package.name;
            let sdk = apple_sdk::find()
                .map_err(|e| format!("package `{name}`, C library `{lib}`: {e}"))?;
            add(b"sdk");
            add(apple_sdk::version(&sdk).as_bytes());
        }
    }
    // velt.h's functions are inline: a library built against one copy of it has its table's
    // layout compiled in.
    if let Some(dir) = req.velt_h {
        add(&read(&dir.join(VELT_H))?);
    }
    for file in native_files(req.root)? {
        add(file.as_bytes());
        add(&read(&req.root.join(&file))?);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The files under `native/` (relative to `root`, `/`-separated, sorted), as the package ships them.
pub fn native_files(root: &Path) -> Result<Vec<String>, String> {
    let mut files: Vec<String> = crate::contents::list_files(root)?
        .into_iter()
        .filter(|f| f.starts_with(&format!("{C_SOURCES_DIR}/")))
        .collect();
    files.sort();
    Ok(files)
}

pub(super) struct Tool<'a> {
    zig: &'a Path,
    cache: &'a Path,
    target: &'a str,
    /// velt.h's directory, searched for `<velt.h>` ([`CBuildRequest::velt_h`]).
    velt_h: Option<&'a Path>,
    stop: &'a Stop,
}

impl Tool<'_> {
    /// zig itself, absolute: what runs it has other directories.
    pub(super) fn zig_path(&self) -> PathBuf {
        crate::relpath::plain(&crate::relpath::absolute(self.zig))
    }

    /// The target as zig names it.
    pub(super) fn target_name(&self) -> &str {
        self.target
    }

    /// The variables that keep zig's caches in one place.
    pub(super) fn caches(&self) -> [(&'static str, PathBuf); 2] {
        let cache = crate::relpath::plain(&crate::relpath::absolute(self.cache));
        ["ZIG_GLOBAL_CACHE_DIR", "ZIG_LOCAL_CACHE_DIR"].map(|name| (name, cache.clone()))
    }

    /// `zig <args>` in `dir`, with zig's caches in one place and the clock fixed (C's `__DATE__`
    /// and `__TIME__`, a DLL's timestamp). `Err` holds what it printed.
    pub(super) fn run(&self, dir: &Path, args: &[String]) -> Result<(), String> {
        self.output(dir, args).map(drop)
    }

    /// What [`Tool::run`] prints on stderr when it succeeds.
    pub(super) fn output(&self, dir: &Path, args: &[String]) -> Result<String, String> {
        // No verbatim directory (`\\?\E:\pkg`, a canonical path on Windows): a relative path
        // under it, `-I.`'s `./native/x.h` too, would keep its `/`, which a verbatim path doesn't
        // read as a separator.
        let mut command = Command::new(self.zig);
        command.args(args).current_dir(crate::relpath::plain(dir));
        for (name, _) in std::env::vars_os().filter(|(name, _)| steers(name)) {
            command.env_remove(name);
        }
        command.envs(self.caches()).env("SOURCE_DATE_EPOCH", "0");
        let (done, stderr) = runs::run(&mut command, self.stop)
            .map_err(|e| format!("cannot run `{}`: {e}", self.zig.display()))?;
        if done {
            return Ok(stderr);
        }
        Err(format!(
            "`zig {}` failed:\n{}",
            args.first().map(String::as_str).unwrap_or(""),
            stderr.trim()
        ))
    }
}

/// Does the variable `name` change what zig, clang or lld make of the same arguments? They add this
/// machine's directories to every include (`CPATH`), options to every compile (`CCC_OVERRIDE_OPTIONS`),
/// another C library (`ZIG_LIBC`). None is in a bundle's key, so none reaches them. (`ZIG_LIB_DIR` says where
/// zig is installed: [`kept`].)
fn steers(name: &std::ffi::OsStr) -> bool {
    const NAMES: [&str; 17] = [
        "CPATH",
        "C_INCLUDE_PATH",
        "CPLUS_INCLUDE_PATH",
        "OBJC_INCLUDE_PATH",
        "OBJCPLUS_INCLUDE_PATH",
        "LIBRARY_PATH",
        "COMPILER_PATH",
        "GCC_EXEC_PREFIX",
        "SDKROOT",
        "MACOSX_DEPLOYMENT_TARGET",
        "DEPENDENCIES_OUTPUT",
        "SUNPRO_DEPENDENCIES",
        "INCLUDE",
        "LIB",
        "LIBPATH",
        "CL",
        "_CL_",
    ];
    let name = name.to_string_lossy().to_uppercase();
    let starts = |with: &str| name.starts_with(with);
    NAMES.contains(&name.as_str())
        || ["CCC_", "CLANG_", "RC_DEBUG_", "LLD_"]
            .into_iter()
            .any(starts)
        || starts("ZIG_") && name != ZIG_LIB_DIR
}

const ZIG_LIB_DIR: &str = "ZIG_LIB_DIR";

/// Build every library of the package into the bundle directory `bundle`: the C sources are compiled,
/// the crates built, and each C library is linked after the libraries of the package it calls
/// ([`together`]). An error has the library it is of.
fn build_libraries(
    req: &CBuildRequest,
    tool: &Tool,
    bundle: &Path,
) -> Result<BTreeMap<String, CLibraryFiles>, (Option<String>, String)> {
    let of = |lib: &str| {
        let lib = lib.to_string();
        |e: String| (Some(lib), e)
    };
    let mut files = BTreeMap::new();
    let mut symbols = BTreeMap::new();
    let mut crates = BTreeSet::new();
    let several = req.manifest.c_source_libraries(req.target).count() > 1;
    for (lib, config) in req.manifest.c_source_libraries(req.target) {
        if config.crate_dir.is_some() {
            continue;
        }
        let (made, objects) = compile_library(req, lib, config, tool, bundle).map_err(of(lib))?;
        files.insert(lib.clone(), made);
        if several {
            let read = together::of_objects(objects.iter()).map_err(of(lib))?;
            symbols.insert(lib.clone(), read);
        }
    }
    for (lib, config) in req.manifest.c_source_libraries(req.target) {
        let Some(dir) = &config.crate_dir else {
            continue;
        };
        let made = super::crate_build::build_library(req, lib, dir, tool, bundle)
            .map_err(|e| together::explain_crate(&e, lib, &symbols).unwrap_or(e))
            .map_err(of(lib))?;
        crates.insert(lib.clone());
        if several {
            let shared = bundle.join(&made.shared);
            let read = together::of_shared(&shared).map_err(of(lib))?;
            symbols.insert(lib.clone(), read);
        }
        files.insert(lib.clone(), made);
    }
    // A name that the C library has, or a system library that the package says it links, is that one's:
    // a neighbour with a function of its own by that name (vendored sources often bring a `strdup`)
    // isn't called for it.
    let given: BTreeMap<String, BTreeSet<String>> = (symbols.keys())
        .map(|lib| (lib.clone(), together::given_by_others(&symbols, lib)))
        .collect();
    for (lib, names) in given {
        if let Some(of_lib) = symbols.get_mut(&lib).filter(|_| !crates.contains(&lib)) {
            let system = system_names::found(req, &lib, names, tool, bundle).map_err(of(&lib))?;
            of_lib.undefined.retain(|name| !system.contains(name));
        }
    }
    let order = match several {
        true => together::order(&symbols, &crates).map_err(|e| (None, e))?,
        false => files.keys().map(|l| (l.clone(), Vec::new())).collect(),
    };
    for (lib, calls) in order.iter().filter(|(lib, _)| !crates.contains(lib)) {
        let calls: Vec<&CLibraryFiles> = calls.iter().map(|c| &files[c]).collect();
        link_shared(req, lib, (&files[lib], &calls), tool, bundle).map_err(of(lib))?;
    }
    clean(&bundle.join(OBJECTS)).map_err(|e| (None, e))?;
    Ok(files)
}

/// Where a library's objects are while its bundle is built.
const OBJECTS: &str = "objects";

/// Compile `library`'s sources for the target, and put the static library of `lib` in the bundle
/// directory `bundle`: the files it is to have, and its objects.
fn compile_library(
    req: &CBuildRequest,
    lib: &str,
    library: &CLibraryConfig,
    tool: &Tool,
    bundle: &Path,
) -> Result<(CLibraryFiles, Vec<PathBuf>), String> {
    let config = &library.for_target(req.target);
    let objects = bundle.join(OBJECTS).join(lib);
    let mkdir = |d: &Path| {
        std::fs::create_dir_all(d).map_err(|e| format!("cannot create `{}`: {e}", d.display()))
    };
    mkdir(&objects)?;
    for source in &config.sources {
        if !req.root.join(source).is_file() {
            return Err(format!("source `{source}` is not in the package"));
        }
    }
    let links = library.links_for(req.target);
    let sdk = match apple_sdk::needed(req.target, config, &links) {
        true => Some(apple_sdk::find()?),
        false => None,
    };
    compile_all(req.root, config, (tool, sdk.as_deref()), &objects)?;
    let names: Vec<String> = (0..config.sources.len()).map(object_name).collect();
    let files = c_library_files(&req.manifest.package.name, lib, req.target);
    mkdir(&bundle.join("shared"))?;
    if let Some(static_lib) = &files.static_lib {
        mkdir(&bundle.join("static"))?;
        // Named relative to the objects' directory, which the archive records.
        let mut args = vec!["ar".to_string(), "rcsD".to_string()];
        if req.target.contains("apple") {
            args.push("--format=darwin".to_string());
        }
        args.push(absolute(&bundle.join(static_lib))?);
        args.extend(names.iter().cloned());
        tool.run(&objects, &args)?;
    }
    let objects = names.iter().map(|n| objects.join(n)).collect();
    Ok((files, objects))
}

/// `n.o`: a source's object, by its place in `sources` (two sources can share a file name).
fn object_name(n: usize) -> String {
    format!("{n}.o")
}

/// `path` as zig's argument: absolute, without a verbatim prefix ([`crate::relpath::plain`]).
fn absolute(path: &Path) -> Result<String, String> {
    let path = crate::relpath::plain(&crate::relpath::absolute(path));
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| format!("`{}` is not valid UTF-8", path.display()))
}

/// Compile each of `config`'s sources, some at once ([`runs`]), into `objects`. Each runs in the package's
/// root with its path relative to it, so no directory of this machine's reaches the object.
fn compile_all(
    root: &Path,
    config: &CLibraryConfig,
    (tool, sdk): (&Tool, Option<&Path>),
    objects: &Path,
) -> Result<(), String> {
    let sdk_arg = sdk.map(absolute).transpose()?;
    let sdk_arg = sdk_arg.as_deref();
    runs::each(config.sources.len(), |n| {
        let source = &config.sources[n];
        let object = absolute(&objects.join(object_name(n)))?;
        let deps = objects.join(format!("{n}.d"));
        let deps_arg = absolute(&deps)?;
        let mut args = compile_args(tool.target, (config, sdk_arg), source, &object, &deps_arg);
        if let Some(dir) = tool.velt_h {
            args.push(format!("-isystem{}", crate::relpath::plain(dir).display()));
        }
        tool.run(root, &args)
            .map_err(|e| format!("compiling `{source}`: {e}"))?;
        let list = std::fs::read_to_string(&deps).map_err(|e| {
            format!("compiling `{source}`: zig wrote no list of the files it read: {e}")
        })?;
        check_reads(root, (tool.zig, sdk, tool.velt_h), source, &list)
    })
}

/// `zig cc`'s arguments for `source` of `config`, against the macOS SDK `sdk` if given
/// ([`apple_sdk`]).
fn compile_args(
    zig_target: &str,
    (config, sdk): (&CLibraryConfig, Option<&str>),
    source: &str,
    object: &str,
    deps: &str,
) -> Vec<String> {
    let mut args: Vec<String> = ["cc", "-target", zig_target]
        .iter()
        .map(|s| s.to_string())
        .collect();
    args.extend(CFLAGS.iter().map(|s| s.to_string()));
    args.extend(defines_args(&config.defines));
    args.extend(includes_args(&config.includes));
    args.extend(sdk.map(apple_sdk::compile_args).unwrap_or_default());
    // A `.m` (only under `platforms.darwin`) is Objective-C by its extension.
    args.extend(["-c".to_string(), source.to_string()]);
    args.extend(["-o".to_string(), object.to_string()]);
    args.extend(["-MD", "-MT", "deps", "-MF", deps].map(str::to_string));
    args
}

/// Refuse a file that compiling `source` read (`list`, clang's dependency list) outside the
/// package's `native/` and zig's own headers: the build's key covers only `native/`, and only
/// `native/` is published, so a file elsewhere (`#include "../inc/x.h"`, `-I.`'s package root)
/// would neither rebuild the library when it changes nor reach those who rebuild it. The macOS
/// SDK's headers (`sdk`, [`apple_sdk`]) are the system's, as zig's are. velt.h (in `velt_h`, the
/// toolchain's) is read too: the build's key covers it.
fn check_reads(
    root: &Path,
    (zig, sdk, velt_h): (&Path, Option<&Path>, Option<&Path>),
    source: &str,
    list: &str,
) -> Result<(), String> {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let native = canonical(&root.join(C_SOURCES_DIR));
    let toolchain = canonical(zig).parent().map(Path::to_path_buf);
    let sdk = sdk.map(canonical);
    let velt_h = velt_h.map(|d| canonical(&d.join(VELT_H)));
    for file in dependency_paths(list) {
        let path = canonical(&root.join(&file));
        let inside = path.starts_with(&native)
            || toolchain.as_ref().is_some_and(|t| path.starts_with(t))
            || sdk.as_ref().is_some_and(|s| path.starts_with(s))
            || velt_h.as_ref() == Some(&path);
        if !inside {
            return Err(format!(
                "`{source}` includes `{file}`, which is outside `{C_SOURCES_DIR}/`: a library's C files are all under `{C_SOURCES_DIR}/`, which is what the package ships and what its build is keyed on"
            ));
        }
    }
    Ok(())
}

/// The paths of clang's dependency list (`-MD -MT deps`) `deps: a.h b\\ c.h \\\n d.h`: separated by white space,
/// with `\\ `, `\\#` and `$$` for what make would read otherwise. Other backslashes are a Windows
/// path's.
pub fn dependency_paths(list: &str) -> Vec<String> {
    let list = list.strip_prefix("deps:").unwrap_or(list);
    let mut paths = Vec::new();
    let mut path = String::new();
    let mut chars = list.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some(' ' | '#')) | ('$', Some('$')) => path.extend(chars.next()),
            ('\\', Some('\n' | '\r')) => {}
            (c, _) if c.is_whitespace() => {
                if !path.is_empty() {
                    paths.push(std::mem::take(&mut path));
                }
            }
            (c, _) => path.push(c),
        }
    }
    if !path.is_empty() {
        paths.push(path);
    }
    paths
}

/// `-I<dir>` for each of `includes` (directories under `native/`, relative to the package root,
/// where compiles run), after the root's own `-I.`.
pub fn includes_args(includes: &[String]) -> Vec<String> {
    includes.iter().map(|dir| format!("-I{dir}")).collect()
}

/// `-DNAME=value` for each of `defines`.
pub fn defines_args(defines: &[(String, String)]) -> Vec<String> {
    defines
        .iter()
        .map(|(name, value)| format!("-D{name}={value}"))
        .collect()
}

/// Link the objects of `lib` into its shared library, with the system libraries it `links` on
/// Windows and the libraries of the package it `calls`, which are found beside it. A library's name
/// is its own on every target: the executable records it, not this machine's path.
fn link_shared(
    req: &CBuildRequest,
    lib: &str,
    (files, calls): (&CLibraryFiles, &[&CLibraryFiles]),
    tool: &Tool,
    bundle: &Path,
) -> Result<(), String> {
    let library = (req.manifest.c_source_libraries(req.target)).find(|(name, _)| *name == lib);
    let (_, library) = library.ok_or("ICE: a library that isn't the package's")?;
    let links = library.links_for(req.target);
    let sources = library.for_target(req.target).sources.len();
    let objects = &bundle.join(OBJECTS).join(lib);
    let shared = bundle.join(&files.shared);
    let file = shared
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut args: Vec<String> = ["cc", "-target", tool.target, "-shared"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    args.extend(["-o".to_string(), absolute(&shared)?]);
    args.extend((0..sources).map(object_name));
    for called in calls {
        let file = called.import_lib.as_ref().unwrap_or(&called.shared);
        args.push(absolute(&bundle.join(file))?);
    }
    args.push(STRIP.to_string());
    if req.target.contains("apple") {
        args.push(format!("-Wl,-install_name,@rpath/{file}"));
        // A function the program exports (`@export("c_name")`, #2203 step 5) is the library's
        // to call: Apple's linker refuses an undefined symbol in a shared library unless told to
        // leave it to the loader, which finds it in the executable when the library loads.
        args.push("-Wl,-undefined,dynamic_lookup".to_string());
        if !calls.is_empty() {
            args.push("-Wl,-rpath,@loader_path".to_string());
        }
    } else if let Some(import) = &files.import_lib {
        // Every function of the library, as elsewhere, without `__declspec(dllexport)`. clang
        // records zig's random temporary path in a Windows object whatever `-g0` says, so only
        // the DLL is reproducible: [`STRIP`] drops that record and the debug database, and
        // `SOURCE_DATE_EPOCH` sets its timestamp. Without `--out-implib`, the import library is
        // named after an object.
        args.push("-Wl,--export-all-symbols".to_string());
        args.push(format!(
            "-Wl,--out-implib,{}",
            absolute(&bundle.join(import))?
        ));
        // A DLL resolves every symbol when it links, so the system libraries it calls are its
        // own (`gdi32`); elsewhere the program's link brings them (`c_decls::links`), as zig
        // searches no system directory when it links for a named target. Windows
        // builds no static library, so release programs load the DLL too (veltc's
        // `c_source_platforms` `win32_sources_and_links_build_and_link`).
        args.extend(links.iter().map(|l| format!("-l{l}")));
    } else {
        args.extend([format!("-Wl,-soname,{file}"), "-lm".to_string()]);
        if !calls.is_empty() {
            args.push("-Wl,-rpath,$ORIGIN".to_string());
        }
    }
    tool.run(objects, &args)?;
    if let Some(import) = &files.import_lib {
        if !bundle.join(import).is_file() {
            return Err(format!(
                "zig wrote no import library for `{}`",
                c_library_name(&req.manifest.package.name, lib)
            ));
        }
    }
    Ok(())
}

/// An exclusive lock on the bundle directory `out` (the file `<out>.lock` beside it), released
/// when the result is dropped.
fn lock_bundle(out: &Path) -> Result<std::fs::File, String> {
    let path = out.with_extension("lock");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("cannot open `{}`: {e}", path.display()))?;
    file.lock()
        .map_err(|e| format!("cannot lock `{}`: {e}", path.display()))?;
    Ok(file)
}

#[cfg(test)]
mod tests;
