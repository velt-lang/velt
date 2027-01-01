//! What cargo builds a package's `crate` with, so that its library neither needs a newer system
//! than the runtime does nor names a directory of this machine:
//!
//! - For Linux with glibc, the linker, C compiler and archiver of the build are the pinned zig for
//!   [`velt_toolchain::zig::build_target`], as for C `sources`: the library asks for no symbol of a
//!   newer glibc, whatever the machine's own, and links for the other architecture too. rustc and
//!   build scripts take a program without arguments, so each is a small script beside cargo's
//!   target directory. (On a Windows machine there are none, and cargo has the tools it finds.)
//! - For iOS, rustc and the `cc` crate find Xcode's clang and its SDK themselves; they are told the
//!   oldest system, and bindgen the SDK and the target ([`ios_bindgen`]).
//! - rustc writes a path of this machine (a panic's place, debug information) as the one it has in
//!   the package, in cargo's home or in Rust's sources ([`Remap`]), for every crate of the build.
//! - The static library has no name but the crate's functions for others ([`keep_names`]), so a
//!   program can have the crates of several packages, whichever rustc built each.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use velt_common::target::ios_oldest;

use super::c_build::{apple_sdk, Tool};
use crate::relpath::{absolute, plain};

/// Part of a bundle's key: raised when the same crate and tools give another library.
pub(super) const VERSION: &str = "crate 3";

/// Directories of this machine and what is written for them, the more general first: of several
/// that hold a path, the last is taken.
pub(super) struct Remap(Vec<(PathBuf, String)>);

impl Remap {
    /// For the crate at `root` in the package at `package`, built with `zig` into `target_dir`.
    pub(super) fn new(package: &Path, root: &Path, zig: &Tool, target_dir: &Path) -> Remap {
        let mut out = Remap(Vec::new());
        if let Some(dir) = zig.zig_path().parent() {
            out.add(dir, "/zig");
        }
        if let Some(home) = cargo_home(root) {
            out.add(&home, "/cargo");
        }
        if let Some((sources, as_built)) = Rust::of(root).and_then(|r| r.sources()) {
            out.add(&sources, &as_built);
        }
        let native = crate::manifest::C_SOURCES_DIR;
        out.add(&package.join(native), native);
        out.add(target_dir, "/target");
        out
    }

    fn add(&mut self, dir: &Path, to: &str) {
        let dir = plain(&absolute(dir));
        // A symbolic link's target: a tool may name either.
        let real = dir.canonicalize().map(|d| plain(&d));
        if let Some(real) = real.ok().filter(|r| *r != dir) {
            self.0.push((real, to.to_string()));
        }
        self.0.push((dir, to.to_string()));
    }

    /// rustc's arguments.
    fn rustc(&self) -> impl Iterator<Item = String> + '_ {
        (self.0.iter()).map(|(dir, to)| format!("--remap-path-prefix={}={to}", dir.display()))
    }

    /// clang's arguments, for the C files of build scripts.
    fn clang(&self) -> impl Iterator<Item = String> + '_ {
        (self.0.iter()).map(|(dir, to)| format!("-ffile-prefix-map={}={to}", dir.display()))
    }
}

/// cargo's home, with the sources of the crates it downloads.
pub(super) fn cargo_home(root: &Path) -> Option<PathBuf> {
    match std::env::var_os("CARGO_HOME").filter(|v| !v.is_empty()) {
        Some(home) => Some(root.join(home)),
        None => std::env::home_dir().map(|h| h.join(".cargo")),
    }
}

/// The Rust toolchain that builds the crate at a directory.
struct Rust {
    sysroot: PathBuf,
    /// `rustc -vV`: the compiler's own target and commit among it.
    version: String,
}

impl Rust {
    fn of(root: &Path) -> Option<Rust> {
        let ask = |args: &[&str]| {
            let o = (Command::new(super::crate_build::rustc()).args(args))
                .current_dir(root)
                .output();
            let o = o.ok().filter(|o| o.status.success())?;
            Some(String::from_utf8_lossy(&o.stdout).into_owned())
        };
        Some(Rust {
            sysroot: PathBuf::from(ask(&["--print", "sysroot"])?.trim_end()),
            version: ask(&["-vV"])?,
        })
    }

    fn field(&self, name: &str) -> Option<&str> {
        let mut lines = self.version.lines();
        lines.find_map(|l| l.strip_prefix(name)?.strip_prefix(": "))
    }

    /// Where the standard library's sources are (rustup's `rust-src`), whose generic functions are
    /// compiled into a crate, and the name they have in the prebuilt one.
    fn sources(&self) -> Option<(PathBuf, String)> {
        let hash = self.field("commit-hash")?;
        let sources = self.sysroot.join("lib/rustlib/src/rust");
        Some((sources, format!("/rustc/{hash}")))
    }

    /// The `objcopy` that rustc strips programs with, and where it has its libraries.
    fn objcopy(&self) -> Option<(PathBuf, PathBuf)> {
        let of_host = self.sysroot.join("lib/rustlib").join(self.field("host")?);
        let program = of_host.join("bin/rust-objcopy");
        program
            .is_file()
            .then(|| (program, self.sysroot.join("lib")))
    }
}

/// Give `cargo` (a build for `target` of the crate at `root`) its tools and flags. `scripts` is a
/// directory for the scripts; `more` are flags of rustc's beside those of the paths.
pub(super) fn configure(
    cargo: &mut Command,
    target: &str,
    root: &Path,
    remap: &Remap,
    zig: &Tool,
    scripts: &Path,
    more: &[&str],
) -> Result<(), String> {
    let name = target.replace('-', "_");
    let more = more.iter().map(|f| f.to_string());
    let ours: Vec<String> = remap.rustc().chain(more).collect();
    let configs = cargo_configs(root, cargo_home(root));
    match rustflags(&configs, target, ours, &|v| std::env::var(v).ok()) {
        Flags::Env(flags) => {
            cargo.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\u{1f}"));
        }
        Flags::Config(flags) => {
            let flags = toml::Value::Array(flags.into_iter().map(toml::Value::String).collect());
            cargo.args(["--config", &format!("target.{target}.rustflags={flags}")]);
        }
    }
    if with_zig(target) {
        let linker = script(scripts, "zig-cc", &compiler(zig, "cc", target, remap)?)?;
        let cxx = script(scripts, "zig-c++", &compiler(zig, "c++", target, remap)?)?;
        let ar = format!("#!/bin/sh\nexec {} ar \"$@\"\n", quoted(&zig.zig_path())?);
        let ar = script(scripts, "zig-ar", &ar)?;
        tools(cargo, target, [&linker, &cxx, &ar]);
        cargo.envs(zig.caches());
    } else if let Some(ndk) = zig.ndk() {
        let first = [
            quoted(&ndk.program("clang"))?,
            "-target".to_string(),
            zig.target_name().to_string(),
            "-g0".to_string(),
        ];
        let cxx = quoted(&ndk.program("clang++"))?;
        let linker = script(scripts, "ndk-cc", &stripped(&first, remap, ""))?;
        let cxx = [&[cxx], &first[1..]].concat();
        let cxx = script(scripts, "ndk-c++", &stripped(&cxx, remap, ""))?;
        let ar = ndk.program("llvm-ar").into_os_string();
        tools(cargo, target, [&linker, &cxx, &ar]);
        let sysroot = ndk.sysroot();
        // The author's own, with what this variable would hide.
        let more = std::env::var(format!("{BINDGEN}_{name}")).or_else(|_| std::env::var(BINDGEN));
        let more = more.unwrap_or_default();
        let args = bindgen_args(zig.target_name(), &sysroot, &more);
        cargo.env(format!("{BINDGEN}_{name}"), args);
    } else if target.contains("apple") {
        for variable in ["CFLAGS", "CXXFLAGS"] {
            let names = [format!("{variable}_{target}"), format!("{variable}_{name}")];
            let others = [format!("TARGET_{variable}"), variable.to_string()];
            let set = names.iter().chain(&others).find_map(std::env::var_os);
            let mut flags = set.unwrap_or_default();
            // The variable holds flags apart by white space, so a directory with some stays.
            for flag in remap.clang().filter(|f| !f.contains(char::is_whitespace)) {
                flags.push(" ");
                flags.push(flag);
            }
            cargo.envs(names.map(|n| (n, flags.clone())));
        }
        if zig.is_xcode() {
            // rustc and the `cc` crate would each choose an oldest system of their own.
            cargo.env("IPHONEOS_DEPLOYMENT_TARGET", ios_oldest());
            // bindgen reads the first of these that is set, so the author's flags come along.
            let all = "BINDGEN_EXTRA_CLANG_ARGS";
            let first = format!("{all}_{target}");
            let set = [first.clone(), format!("{all}_{name}"), all.to_string()];
            let set = set.iter().find_map(|v| std::env::var(v).ok());
            let sdk = quoted(&apple_sdk::find(target)?)?;
            cargo.env(first, ios_bindgen(zig.target_name(), &sdk, set.as_deref()));
        }
    }
    Ok(())
}

/// bindgen's arguments for iOS, with the author's own (`set`) after them: its clang is no part of Xcode,
/// so it finds no headers alone, and older ones take Rust's `-sim` for clang's. `sdk` is a word of the shell's.
fn ios_bindgen(clang_target: &str, sdk: &str, set: Option<&str>) -> String {
    let ours = format!("--target={clang_target} -isysroot {sdk}");
    match set {
        Some(set) => format!("{ours} {set}"),
        None => ours,
    }
}

/// bindgen's variable for clang's arguments, which it also reads with the target behind it.
const BINDGEN: &str = "BINDGEN_EXTRA_CLANG_ARGS";

/// What a crate's bindgen needs to read the headers in `sysroot` for `target`, as it has a clang of its own
/// that knows neither; `more` is the author's own. It splits them as a shell does.
fn bindgen_args(target: &str, sysroot: &Path, more: &str) -> String {
    let args = format!(
        "--target={target} --sysroot={}",
        quote(&sysroot.display().to_string())
    );
    format!("{args} {more}").trim_end().to_string()
}

/// Names a build for `target` its C compiler, which is the linker too, its C++ compiler and its archiver.
fn tools(cargo: &mut Command, target: &str, [cc, cxx, ar]: [&OsString; 3]) {
    let name = target.replace('-', "_");
    let upper = name.to_uppercase();
    cargo.env(format!("CARGO_TARGET_{upper}_LINKER"), cc);
    for (variable, tool) in [("CC", cc), ("CXX", cxx), ("AR", ar)] {
        // The `cc` crate asks for the first name before the second.
        cargo.env(format!("{variable}_{target}"), tool);
        cargo.env(format!("{variable}_{name}"), tool);
    }
}

/// Whether the crates for `target` are linked by zig or the NDK, which add C++'s library to a shared one.
pub(super) fn links(target: &str) -> bool {
    elf_tools(target)
}

/// Whether zig links the crates for `target`.
fn with_zig(target: &str) -> bool {
    elf_tools(target) && !target.contains("android")
}

/// Whether this machine has what takes a crate's library for `target` apart ([`keep_names`]).
fn elf_tools(target: &str) -> bool {
    cfg!(unix) && target.contains("linux")
}

/// How cargo is told rustc's flags: it takes those of one place only.
#[derive(Debug, PartialEq, Eq)]
enum Flags {
    /// `CARGO_ENCODED_RUSTFLAGS`, which goes before all others.
    Env(Vec<String>),
    /// `target.<triple>.rustflags`, which cargo joins with the `target` ones of its own files.
    Config(Vec<String>),
}

/// The author's own flags for a build, with `ours` after them. `build.rustflags` of cargo's `files`
/// count only where no `target` has some, so they are repeated beside ours then.
fn rustflags(
    files: &[toml::Table],
    target: &str,
    ours: Vec<String>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Flags {
    let split = |s: &str, at: &str| -> Vec<String> {
        let parts = s.split(at).map(str::trim).filter(|p| !p.is_empty());
        parts.map(str::to_string).collect()
    };
    let named = match (env("CARGO_ENCODED_RUSTFLAGS"), env("RUSTFLAGS")) {
        (Some(flags), _) => Some(split(&flags, "\u{1f}")),
        (None, Some(flags)) => Some(split(&flags, " ")),
        (None, None) => None,
    };
    if let Some(mut flags) = named {
        flags.extend(ours);
        return Flags::Env(flags);
    }
    let of_target = files.iter().any(|f| {
        let targets = f.get("target").and_then(|t| t.as_table());
        targets.into_iter().flatten().any(|(name, t)| {
            // Which `cfg(…)` holds is cargo's to say: one that doesn't costs the `build` ones.
            (name == target || name.starts_with("cfg(")) && t.get("rustflags").is_some()
        })
    });
    let mut flags = Vec::new();
    // The nearest file's come last, as in cargo.
    for file in files.iter().rev().filter(|_| !of_target) {
        match file.get("build").and_then(|b| b.get("rustflags")) {
            Some(toml::Value::String(s)) => flags.extend(split(s, " ")),
            Some(toml::Value::Array(a)) => {
                flags.extend(a.iter().filter_map(|f| f.as_str()).map(str::to_string));
            }
            _ => {}
        }
    }
    flags.extend(ours);
    Flags::Config(flags)
}

/// The configuration files cargo reads for the crate at `root`, the nearest first.
pub(super) fn cargo_configs(root: &Path, home: Option<PathBuf>) -> Vec<toml::Table> {
    let mut dirs: Vec<PathBuf> = root.ancestors().map(|d| d.join(".cargo")).collect();
    if let Some(home) = home.filter(|h| !dirs.contains(h)) {
        dirs.push(home);
    }
    let read = |dir: PathBuf| {
        let text = ["config", "config.toml"]
            .iter()
            .find_map(|f| std::fs::read_to_string(dir.join(f)).ok())?;
        text.parse().ok()
    };
    dirs.into_iter().filter_map(read).collect()
}

/// The script that is `zig <cc>` for `target`: a linker and a C compiler that takes a gcc's
/// arguments. The `cc` crate tells a clang its target in Rust's name, and rustc asks an arm64 linker to
/// work around a fault of the first Cortex-A53: zig knows neither.
///
/// zig's debug information and checks for undefined behaviour are off unless asked for, as in
/// other compilers. A system library the crate links (`X11`) is searched where this machine has
/// it, which zig does only for the machine's own target.
fn compiler(zig: &Tool, cc: &str, target: &str, remap: &Remap) -> Result<String, String> {
    let first = [
        quoted(&zig.zig_path())?,
        cc.to_string(),
        "-target".to_string(),
        zig.target_name().to_string(),
        "-g0".to_string(),
        "-fno-sanitize=undefined".to_string(),
    ];
    let host = target.starts_with(std::env::consts::ARCH) && cfg!(target_os = "linux");
    let dirs = library_dirs().into_iter().filter(|d| host && d.is_dir());
    let last: String = dirs
        .map(|d| format!(" {}", quote(&format!("-L{}", d.display()))))
        .collect();
    Ok(stripped(&first, remap, &last))
}

/// A script that runs the compiler `first` (words of the shell's) with its arguments but for those that
/// [`compiler`] tells of, and with `last` for a link.
fn stripped(first: &[String], remap: &Remap, last: &str) -> String {
    let mut first = first.to_vec();
    first.extend(remap.clang().map(|flag| quote(&flag)));
    format!(
        r#"#!/bin/sh
left=$#
while [ "$left" -gt 0 ]; do
  arg=$1
  shift
  left=$((left - 1))
  case $arg in
    --target=* | -Wl,--fix-cortex-a53-843419) ;;
    *) set -- "$@" "$arg" ;;
  esac
done
case " $* " in
  *" -c "* | *" -E "* | *" -S "*) exec {first} "$@" ;;
  *) exec {first} "$@"{last} ;;
esac
"#,
        first = first.join(" ")
    )
}

/// Make the static library `archive` of the crate at `root` one object that has the names of `exports`,
/// the shared library's, for others, and all else for itself. A crate's archive has Rust's standard
/// library, whose names meet those of another crate's in a program: it can't have two built by
/// other versions of rustc, or one with `lto = true` beside another. So do the names of C libraries
/// both have compiled in. Like a program, the object takes of the archive what the exports need, and
/// what the shared library has though nothing names it ([`is_found_by_section`]).
pub(super) fn keep_names(
    archive: &Path,
    root: &Path,
    target: &str,
    exports: &BTreeSet<String>,
    zig: &Tool,
    dir: &Path,
) -> Result<(), String> {
    let dir = &dir.join("names");
    let failed = |e: std::io::Error| format!("cannot write in `{}`: {e}", dir.display());
    let apple = target.contains("apple");
    let objcopy = Rust::of(root).and_then(|r| r.objcopy());
    if exports.is_empty() || !(apple || elf_tools(target) && objcopy.is_some()) {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(failed)?;
    let archive_arg = plain(&absolute(archive)).to_string_lossy().into_owned();
    let mut objects = Vec::new();
    members(archive, |name, bytes| {
        if name.contains(".rcgu.") && object::File::parse(bytes).is_ok_and(is_found_by_section) {
            let object = format!("found-{}.o", objects.len());
            std::fs::write(dir.join(&object), bytes).map_err(failed)?;
            objects.push(object);
        }
        Ok(true)
    })?;
    objects.push(archive_arg.clone());
    let names = exports
        .iter()
        .map(|e| format!("{}{e}", if apple { "_" } else { "" }));
    let names: Vec<String> = names.collect();
    std::fs::write(dir.join("names.txt"), names.join("\n") + "\n").map_err(failed)?;
    let words = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    if apple {
        let arch = if target.starts_with("x86_64") {
            "x86_64"
        } else {
            "arm64"
        };
        // Without debug information, which would be the paths of the archive's objects.
        let mut link = words(&["-arch", arch, "-r", "-nostdlib", "-Wl,-S", "-o", "own.o"]);
        link.push("-Wl,-exported_symbols_list,names.txt".to_string());
        link.extend(names.iter().map(|n| format!("-Wl,-u,{n}")));
        link.extend(objects);
        if zig.is_xcode() {
            // The Mac's own `cc` takes no objects for iOS.
            let of_target = ["cc", "-target", zig.target_name()].map(str::to_string);
            zig.run(dir, &[&of_target, &link[2..]].concat())?;
        } else {
            run(Command::new("cc").args(&link).current_dir(dir))?;
        }
    } else if let Some((objcopy, libraries)) = objcopy {
        // The members of a C++ inline function's group go apart: a linker keeps one of two groups
        // of a name, and a name that is the object's own is missed when its group is left out.
        let mut link = words(&["ld.lld", "-r", "--force-group-allocation", "-o", "all.o"]);
        link.extend(names.iter().flat_map(|n| ["-u".to_string(), n.clone()]));
        link.extend(objects);
        zig.run(dir, &link)?;
        let mut keep = Command::new(objcopy);
        keep.args(["--keep-global-symbols=names.txt", "all.o", "own.o"]);
        // rustc runs it with these for cargo.
        let variable = match cfg!(target_os = "macos") {
            true => "DYLD_FALLBACK_LIBRARY_PATH",
            false => "LD_LIBRARY_PATH",
        };
        run(keep.env(variable, libraries).current_dir(dir))?;
    }
    std::fs::remove_file(archive).map_err(failed)?;
    let mut ar = words(&["ar", "rcsD"]);
    ar.extend(apple.then(|| "--format=darwin".to_string()));
    ar.extend([archive_arg, "own.o".to_string()]);
    zig.run(dir, &ar)?;
    std::fs::remove_dir_all(dir).map_err(failed)
}

/// Whether `object` of a crate has something that is found by the section it is in, so no name asks a
/// linker for it: a constructor, or an entry of a list that a crate as linkme or inventory
/// gathers. rustc keeps those (`#[used]`) in a shared library.
fn is_found_by_section(object: object::File) -> bool {
    use object::{Object, ObjectSection};
    let elf = object.format() == object::BinaryFormat::Elf;
    object.sections().any(|section| {
        let name = section.name().unwrap_or_default();
        let found = match elf {
            // A linker gives a section with the name of a C variable a start and an end.
            true => {
                name.starts_with(".init_array")
                    || name.starts_with(".ctors")
                    || name.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
            }
            false => name == "__mod_init_func" || name.starts_with("__linkm"),
        };
        found && section.size() > 0
    })
}

/// `command`, or what it printed when it fails.
fn run(command: &mut Command) -> Result<(), String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let out = command.output();
    let out = out.map_err(|e| format!("cannot run `{program}`: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(format!("`{program}` failed:\n{}", said.trim()))
}

/// Add C++'s library to the static library `archive` of a crate, when the crate has C++ code (a build
/// script's): zig links its own into the shared library, and a program that links the static
/// one has no C++ compiler that would bring it. Two crates' copies are the same, so a program
/// takes one.
pub(super) fn add_cxx_library(archive: &Path, zig: &Tool, dir: &Path) -> Result<(), String> {
    if !calls_cxx(archive)? {
        return Ok(());
    }
    let words = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    let dir = &dir.join("cxx");
    let failed = |e: std::io::Error| format!("cannot write in `{}`: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    let mut add = words(&["ar", "qsD"]);
    add.push(plain(&absolute(archive)).to_string_lossy().into_owned());
    for (library, path) in cxx_libraries(zig, dir)? {
        // zig's archive has its members by their paths on this machine.
        let mut number = 0;
        members(&path, |_, bytes| {
            let object = format!("{library}-{number}.o");
            number += 1;
            std::fs::write(dir.join(&object), bytes).map_err(failed)?;
            add.push(object);
            Ok(true)
        })?;
    }
    zig.run(dir, &add)?;
    std::fs::remove_dir_all(dir).map_err(failed)
}

/// C++'s static libraries for the target of `zig`, by name, with a directory `dir` to work in.
fn cxx_libraries(zig: &Tool, dir: &Path) -> Result<Vec<(&'static str, PathBuf)>, String> {
    if let Some(ndk) = zig.ndk() {
        // Beside those of each API level.
        let of_level = ndk.libraries(zig.target_name().trim_end_matches(char::is_numeric));
        let of_target = of_level.parent().unwrap_or(&of_level);
        let files = [("libc++", "libc++_static.a"), ("libc++abi", "libc++abi.a")];
        return Ok(files
            .map(|(name, file)| (name, of_target.join(file)))
            .into());
    }
    let words = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    let failed = |e: std::io::Error| format!("cannot write in `{}`: {e}", dir.display());
    std::fs::write(dir.join("empty.cc"), "int velt_empty;\n").map_err(failed)?;
    // The way to be told where zig has them, which it built for the shared library's link.
    let mut link = words(&[
        "build-lib",
        "-dynamic",
        "-fPIC",
        "-fstrip",
        "-O",
        "ReleaseFast",
    ]);
    link.extend(words(&[
        "-lc++",
        "empty.cc",
        "-femit-bin=empty.so",
        "--verbose-link",
    ]));
    link.extend(["-target".to_string(), zig.target_name().to_string()]);
    let said = zig.output(dir, &link)?;
    let [_, (_, cache)] = zig.caches();
    let cache = cache.to_string_lossy();
    let mut found = Vec::new();
    for (library, file) in [("libc++", "libc++.a"), ("libc++abi", "libc++abi.a")] {
        let end = said.find(&format!("/{file}")).map(|at| at + 1 + file.len());
        let path = end.and_then(|end| Some(&said[said[..end].rfind(&*cache)?..end]));
        let path = path.ok_or("zig named no C++ library in its link")?;
        found.push((library, PathBuf::from(path)));
    }
    Ok(found)
}

/// `each` of the files in `archive`, with its name, while it returns true.
fn members(
    archive: &Path,
    mut each: impl FnMut(&str, &[u8]) -> Result<bool, String>,
) -> Result<(), String> {
    let failed = |e: String| format!("cannot read `{}`: {e}", archive.display());
    let data = std::fs::read(archive).map_err(|e| failed(e.to_string()))?;
    let file = object::read::archive::ArchiveFile::parse(&*data);
    for member in file.map_err(|e| failed(e.to_string()))?.members() {
        let member = member.map_err(|e| failed(e.to_string()))?;
        let bytes = member.data(&*data).map_err(|e| failed(e.to_string()))?;
        if !each(&String::from_utf8_lossy(member.name()), bytes)? {
            break;
        }
    }
    Ok(())
}

/// Whether an object of `archive` needs C++'s library: its exceptions, `new` or something of `std`.
fn calls_cxx(archive: &Path) -> Result<bool, String> {
    use object::{Object, ObjectSymbol};
    const STARTS: [&str; 7] = [
        "_ZSt",
        "_ZNSt",
        "_ZNKSt",
        "_ZTVSt",
        "_ZTISt",
        "_ZTVN10__cxxabi",
        "_Zn",
    ];
    let of_cxx =
        |name: &str| name == "__gxx_personality_v0" || STARTS.iter().any(|s| name.starts_with(s));
    let mut found = false;
    members(archive, |_, bytes| {
        // Rust's own metadata is a member too.
        if let Ok(object) = object::File::parse(bytes) {
            let mut undefined = object.symbols().filter(|s| s.is_undefined());
            found = undefined.any(|s| s.name().is_ok_and(of_cxx));
        }
        Ok(!found)
    })?;
    Ok(found)
}

/// Where this machine's linker finds libraries: `$LIBRARY_PATH`, then where Linux distributions keep
/// the 64-bit ones (velt_link
/// `host_libs.rs`, which this crate doesn't depend on, has them for a program's link).
pub(super) fn library_dirs() -> Vec<PathBuf> {
    let multiarch = format!("/usr/lib/{}-linux-gnu", std::env::consts::ARCH);
    let others = ["/usr/lib64", "/usr/lib", "/usr/local/lib"];
    let all = [multiarch].into_iter().chain(others.map(String::from));
    let named = std::env::var_os("LIBRARY_PATH").unwrap_or_default();
    let named = std::env::split_paths(&named).filter(|d| d.is_absolute());
    named.chain(all.map(PathBuf::from)).collect()
}

/// `path` as a word of the shell's.
fn quoted(path: &Path) -> Result<String, String> {
    let text = (path.to_str()).ok_or_else(|| format!("`{}` is not valid UTF-8", path.display()))?;
    Ok(quote(text))
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Write `text` as the program `<dir>/<name>`, unless it is there: cargo builds again what a
/// changed tool built.
fn script(dir: &Path, name: &str, text: &str) -> Result<OsString, String> {
    let path = dir.join(name);
    let failed = |e: std::io::Error| format!("cannot write `{}`: {e}", path.display());
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(path.into());
    }
    std::fs::create_dir_all(dir).map_err(failed)?;
    std::fs::write(&path, text).map_err(failed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&path, mode).map_err(failed)?;
    }
    Ok(path.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(files: &[(&str, &str)], env: &[(&str, &str)]) -> Flags {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("p/native/md");
        std::fs::create_dir_all(&root).unwrap();
        for (file, text) in files {
            let path = tmp.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let env = |name: &str| {
            let found = env.iter().find(|(n, _)| *n == name);
            found.map(|(_, v)| v.to_string())
        };
        rustflags(
            &cargo_configs(&root, None),
            "t-linux",
            vec!["ours".into()],
            &env,
        )
    }

    /// A directory with a space stays one word, and the author's flags come last, where they win.
    #[test]
    fn bindgen_is_told_the_sdk_and_the_target_of_ios() {
        let sdk = quoted(Path::new("/X code/S.sdk")).unwrap();
        let of = |set| ios_bindgen("arm64-apple-ios17.4-simulator", &sdk, set);
        let ours = "--target=arm64-apple-ios17.4-simulator -isysroot '/X code/S.sdk'";
        assert_eq!(of(None), ours);
        assert_eq!(of(Some("-DX=1")), format!("{ours} -DX=1"));
    }

    #[test]
    fn bindgen_is_told_the_target_and_its_headers() {
        let args = |more| {
            bindgen_args(
                "aarch64-linux-android29",
                Path::new("/my ndk/sysroot"),
                more,
            )
        };
        let ours = "--target=aarch64-linux-android29 --sysroot='/my ndk/sysroot'";
        assert_eq!(args(""), ours);
        assert_eq!(args("-DX=1"), format!("{ours} -DX=1"));
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// Whatever place the author's own flags are in, they stay, with ours after them.
    #[test]
    fn the_author_s_flags_stay() {
        assert_eq!(flags(&[], &[]), Flags::Config(strings(&["ours"])));
        let env = [("RUSTFLAGS", "-C  target-cpu=x")];
        let all = strings(&["-C", "target-cpu=x", "ours"]);
        assert_eq!(flags(&[], &env), Flags::Env(all));
        let env = [("CARGO_ENCODED_RUSTFLAGS", "--cfg\u{1f}a b"), env[0]];
        let all = strings(&["--cfg", "a b", "ours"]);
        assert_eq!(flags(&[], &env), Flags::Env(all));
        let build = [
            (
                "p/native/md/.cargo/config.toml",
                "[build]\nrustflags = [\"near\"]\n",
            ),
            ("p/.cargo/config.toml", "[build]\nrustflags = \"far 2\"\n"),
        ];
        let all = strings(&["far", "2", "near", "ours"]);
        assert_eq!(flags(&build, &[]), Flags::Config(all));
        // cargo joins these with ours, and leaves out the `build` ones.
        let target = "[target.t-linux]\nrustflags = [\"t\"]\n";
        let both = [build[0], ("p/.cargo/config.toml", target)];
        assert_eq!(flags(&both, &[]), Flags::Config(strings(&["ours"])));
    }
}
