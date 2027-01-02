//! Building a package's Rust `crate` libraries into its bundle (docs/internals/design/c-ffi.md
//! "Where libraries come from"): a Rust crate is a source language like C, not an ABI. Its
//! `extern "C"` functions are the library, declared with `declare c` like any other, and cargo
//! builds it into the same files a C library's `sources` give: the shared library debug builds
//! and `velt dev` use, the static one release builds link (not on Windows, as for C), and on
//! Windows the import library.
//!
//! cargo builds the crate where it is, with `--locked` (its `Cargo.lock` is part of the package)
//! into a target directory of the bundle's own beside it, so a rebuild is incremental. The files
//! take the library's names ([`c_library_files`]): the shared library records that name (its
//! soname on Linux, install name on macOS), and on Windows, where a DLL's import library names
//! the DLL it was linked as, the import library is written again for the renamed DLL from its
//! exports.

use std::path::{Path, PathBuf};
use std::process::Command;

use velt_common::target::System;

use super::c_build::{CBuildRequest, Tool};
use super::crate_tools::{self, Remap};
use super::{c_library_files, c_runtime, CLibraryFiles};
use crate::manifest::C_SOURCES_DIR;

/// The cargo to build with: `CARGO` (set by cargo for what it runs), else `cargo` on the path.
fn cargo() -> PathBuf {
    std::env::var_os("CARGO")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("cargo"))
}

/// The rustc cargo runs: `RUSTC`, else `rustc` on the path (rustup's, which picks the toolchain
/// as cargo's does).
pub(super) fn rustc() -> PathBuf {
    std::env::var_os("RUSTC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("rustc"))
}

/// What the bundle's key adds for the crate at `dir`: the versions of cargo and rustc that build
/// it for `target`, asked in its directory as the build runs them, where rustup honours the crate's
/// `rust-toolchain.toml`.
pub(super) fn tool_versions(dir: &Path, target: &str) -> Result<String, String> {
    let mut out = format!("{}\n", super::crate_tools::VERSION);
    // Only where it decides something, so the key for another target stays what it was.
    if c_runtime::applies(target) {
        out.push_str(&format!("{}\n", c_runtime::VERSION));
    }
    for mut c in version_commands(dir) {
        let o = c.output().map_err(|e| no_cargo(&e.to_string()))?;
        if !o.status.success() {
            return Err(no_cargo(String::from_utf8_lossy(&o.stderr).trim()));
        }
        out.push_str(&String::from_utf8_lossy(&o.stdout));
    }
    Ok(out)
}

/// `cargo -V` and `rustc -vV`, run in `dir`.
fn version_commands(dir: &Path) -> [Command; 2] {
    [(cargo(), "-V"), (rustc(), "-vV")].map(|(tool, arg)| {
        let mut c = Command::new(tool);
        c.arg(arg).current_dir(dir);
        c
    })
}

/// Refuse the crate at `root` (`dir` in the package) when its `Cargo.lock` is not current, with
/// cargo's own message, as `cargo --locked` would; nothing is written.
pub(super) fn check_lockfile(root: &Path, dir: &str) -> Result<(), String> {
    let o = Command::new(cargo())
        .args(["metadata", "--locked", "--format-version", "1"])
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .current_dir(root)
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .map_err(|e| no_cargo(&format!("cannot run `{}`: {e}", cargo().display())))?;
    if o.status.success() {
        return Ok(());
    }
    Err(format!(
        "crate `{dir}`: `cargo metadata --locked` failed (update its `Cargo.lock` with cargo, then check again):
{}",
        String::from_utf8_lossy(&o.stderr).trim()
    ))
}

fn no_cargo(why: &str) -> String {
    format!(
        "building a Rust crate needs cargo ({why}): install Rust from https://rustup.rs, or use the package's published bundle"
    )
}

/// Build the crate at `dir` (under the package root) as library `lib` into the bundle directory
/// `bundle`.
pub(super) fn build_library(
    req: &CBuildRequest,
    lib: &str,
    dir: &str,
    zig: &Tool,
    bundle: &Path,
) -> Result<CLibraryFiles, String> {
    let root = crate::relpath::plain(&crate::relpath::absolute(&req.root.join(dir)));
    for file in ["Cargo.toml", "Cargo.lock"] {
        if !root.join(file).is_file() {
            return Err(format!(
                "crate `{dir}` has no `{file}`: a crate library is built with `cargo --locked` from both"
            ));
        }
    }
    let files = c_library_files(&req.manifest.package.name, lib, req.target);
    let artifacts = run_cargo(req, dir, &root, &files, zig)?;
    let found = |ext: &str| {
        artifacts
            .iter()
            .find(|f| f.extension().is_some_and(|e| e == ext))
            .ok_or_else(|| format!("cargo built no `.{ext}` of crate `{dir}`"))
    };
    let copy = |from: &Path, to: &str| {
        let to = bundle.join(to);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
        }
        std::fs::copy(from, &to)
            .map(drop)
            .map_err(|e| format!("cannot copy `{}`: {e}", from.display()))
    };
    let (shared_ext, static_ext) = if req.target.contains("windows") {
        ("dll", None)
    } else if req.target.contains("apple") {
        ("dylib", Some("a"))
    } else {
        ("so", Some("a"))
    };
    copy(found(shared_ext)?, &files.shared)?;
    if c_runtime::applies(req.target) {
        let needed = c_runtime::redistributable(&bundle.join(&files.shared))?;
        if !needed.is_empty() {
            (req.needs_redistributable)(lib, &needed);
        }
    }
    if let (Some(to), Some(ext)) = (&files.static_lib, static_ext) {
        copy(found(ext)?, to)?;
        if crate_tools::links(req.target) {
            crate_tools::add_cxx_library(&bundle.join(to), zig, bundle)?;
        }
        let exports = super::together::of_shared(&bundle.join(&files.shared))?.exports;
        let archive = bundle.join(to);
        crate_tools::keep_names(&archive, &root, req.target, &exports, zig, bundle)?;
    }
    if let Some(import) = &files.import_lib {
        import_library(
            &bundle.join(&files.shared),
            &bundle.join(import),
            zig,
            req.target,
        )?;
    }
    Ok(files)
}

/// The files cargo wrote for the crate's library, on Windows with the C runtime that needs no
/// redistributable where the crate builds with it ([`c_runtime`]).
fn run_cargo(
    req: &CBuildRequest,
    dir: &str,
    root: &Path,
    files: &CLibraryFiles,
    zig: &Tool,
) -> Result<Vec<PathBuf>, String> {
    if !c_runtime::applies(req.target) || c_runtime::is_chosen(root, req.target) {
        return cargo_rustc(req, dir, root, files, zig, false);
    }
    match cargo_rustc(req, dir, root, files, zig, true) {
        Err(e) if c_runtime::may_be_why(&e) => cargo_rustc(req, dir, root, files, zig, false),
        built => built,
    }
}

/// `cargo rustc` for the crate's library as a shared and a static library: the files it wrote.
/// `own_runtime`: with Visual C++'s runtime in the DLL.
fn cargo_rustc(
    req: &CBuildRequest,
    dir: &str,
    root: &Path,
    files: &CLibraryFiles,
    zig: &Tool,
    own_runtime: bool,
) -> Result<Vec<PathBuf>, String> {
    let target_dir = crate::relpath::absolute(&req.out.with_extension("cargo"));
    let target_dir = crate::relpath::plain(&target_dir);
    let file = Path::new(&files.shared)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut c = Command::new(cargo());
    c.args([
        "rustc",
        "--lib",
        "--release",
        "--locked",
        "--message-format=json",
    ])
    .args(["--crate-type", "cdylib,staticlib"])
    .args(["--target", req.target])
    .arg("--manifest-path")
    .arg(root.join("Cargo.toml"))
    .arg("--target-dir")
    .arg(&target_dir)
    .current_dir(root)
    .env("CARGO_TERM_COLOR", "never");
    let remap = Remap::new(req.root, root, zig, &target_dir);
    let scripts = target_dir.join("velt-tools");
    let (flags, linked): (&[&str], &[&str]) = match own_runtime {
        true => (&c_runtime::RUSTC_FLAGS, &c_runtime::LINK_ARGS),
        false => (&[], &[]),
    };
    crate_tools::configure(&mut c, req.target, root, &remap, zig, &scripts, flags)?;
    c.arg("--").args(link_args(req.target, &file)).args(linked);
    // As for C `sources`: what a linker adds to a shared library (zig's parts of glibc) has debug
    // information that names directories of this machine. The static library keeps the crate's own.
    c.args(strip_args(req.target));
    let out = c
        .output()
        .map_err(|e| no_cargo(&format!("cannot run `{}`: {e}", cargo().display())))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let mut e = format!(
            "`cargo rustc` failed:\n{}",
            compiler_errors(&stdout, &stderr)
        );
        // rustc's own words, which are among the rendered messages.
        if e.contains("target may not be installed") {
            e.push_str(&format!("\n({})", add_target(req.target, dir, root)));
        }
        return Err(e);
    }
    artifacts(&stdout, &req.root.join(C_SOURCES_DIR), dir)
}

/// rustc's arguments for a shared library without debug information. For iOS Apple's linker leaves it
/// out: the `objcopy` that rustc strips with writes a string table that the linker then refuses
/// (`mis-aligned LINKEDIT string pool`), so none runs, whatever the crate's own profile says.
fn strip_args(target: &str) -> &'static [&'static str] {
    match System::of(target) {
        Some(System::Ios { .. }) => &["-C", "strip=none", "-C", "link-arg=-Wl,-S"],
        _ => &["-C", "strip=debuginfo"],
    }
}

/// What adds Rust's standard library for `target` to the toolchain that builds the crate at `root` (`dir`
/// in the package), which a `rust-toolchain.toml` of the crate's may choose: rustup adds to the one of
/// the directory it runs in.
fn add_target(target: &str, dir: &str, root: &Path) -> String {
    let own = ["rust-toolchain.toml", "rust-toolchain"];
    let place = match own.iter().any(|f| root.join(f).is_file()) {
        true => format!(
            ", run in `{}`: the crate `{dir}` names a toolchain of its own",
            root.display()
        ),
        false => String::new(),
    };
    format!("the Rust standard library for {target} is installed with `rustup target add {target}`{place}")
}

/// What the shared library records as its name: the library's file, found through the rpath.
fn link_args(target: &str, file: &str) -> Vec<String> {
    let arg = |a: String| ["-C".to_string(), format!("link-arg={a}")];
    if target.contains("apple") {
        arg(format!("-Wl,-install_name,@rpath/{file}")).to_vec()
    } else if target.contains("windows") {
        Vec::new()
    } else {
        arg(format!("-Wl,-soname,{file}")).to_vec()
    }
}

/// cargo's failure as a person reads it: the compiler's rendered messages (cargo's JSON on
/// stdout) and cargo's own errors.
fn compiler_errors(stdout: &str, stderr: &str) -> String {
    let mut out: Vec<String> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-message")
        .filter_map(|m| m["message"]["rendered"].as_str().map(str::to_string))
        .collect();
    out.push(stderr.trim().to_string());
    out.join("\n").trim().to_string()
}

/// The files of the root crate's library among cargo's JSON messages (`stdout`), after checking
/// that every crate built from a path is under `native` (the package's `native/`): only that is
/// published and keyed.
fn artifacts(stdout: &str, native: &Path, dir: &str) -> Result<Vec<PathBuf>, String> {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let native = canonical(native);
    let mut files = Vec::new();
    for message in stdout.lines() {
        let Ok(m) = serde_json::from_str::<serde_json::Value>(message) else {
            continue;
        };
        if m["reason"] != "compiler-artifact" {
            continue;
        }
        let local = m["package_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("path+"));
        let manifest = m["manifest_path"].as_str().map(Path::new);
        if let (true, Some(manifest)) = (local, manifest) {
            if !canonical(manifest).starts_with(&native) {
                return Err(format!(
                    "crate `{dir}` depends on `{}`, which is outside `{C_SOURCES_DIR}/`: a crate library's sources are all under `{C_SOURCES_DIR}/`, which is what the package ships and what its build is keyed on",
                    manifest.display()
                ));
            }
        }
        let kinds = m["target"]["crate_types"].as_array();
        if kinds.is_some_and(|k| k.iter().any(|t| t == "cdylib")) {
            files = (m["filenames"].as_array().into_iter().flatten())
                .filter_map(|f| f.as_str().map(PathBuf::from))
                .collect();
        }
    }
    Ok(files)
}

/// Write the import library `import` of the DLL `dll` for its name in the bundle: cargo's names
/// the crate's DLL, which the renamed copy no longer is.
fn import_library(dll: &Path, import: &Path, zig: &Tool, target: &str) -> Result<(), String> {
    use object::{Object, ObjectSection};
    let data = std::fs::read(dll).map_err(|e| format!("cannot read `{}`: {e}", dll.display()))?;
    let file =
        object::File::parse(&*data).map_err(|e| format!("cannot read `{}`: {e}", dll.display()))?;
    let exports = file
        .exports()
        .map_err(|e| format!("cannot read the exports of `{}`: {e}", dll.display()))?;
    let name = dll
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // A variable's export (a `#[no_mangle] static`) is imported through a pointer: `DATA`. It is
    // the export whose address is in no section of code. A program reads it through
    // `__imp_<name>`, which the import library has either way; `DATA` leaves out the thunk, so a
    // reference to the bare symbol is a link error rather than a read of code, as in the import
    // libraries lld writes for C `sources`.
    let code: Vec<(u64, u64)> = file
        .sections()
        .filter(|s| s.kind() == object::SectionKind::Text)
        .map(|s| (s.address(), s.address() + s.size()))
        .collect();
    let mut def = format!("LIBRARY {name}\nEXPORTS\n");
    for export in exports {
        let at = export.address();
        let data = !code.iter().any(|(start, end)| (*start..*end).contains(&at));
        let name = String::from_utf8_lossy(export.name());
        def.push_str(&format!("  {name}{}\n", if data { " DATA" } else { "" }));
    }
    let def_file = import.with_extension("def");
    std::fs::write(&def_file, def)
        .map_err(|e| format!("cannot write `{}`: {e}", def_file.display()))?;
    let machine = if target.starts_with("aarch64") {
        "arm64"
    } else {
        "i386:x86-64"
    };
    let parent = import.parent().unwrap_or(Path::new("."));
    let path = |p: &Path| {
        crate::relpath::plain(&crate::relpath::absolute(p))
            .display()
            .to_string()
    };
    let args = [
        "dlltool".to_string(),
        "-m".to_string(),
        machine.to_string(),
        "-D".to_string(),
        name,
        "-d".to_string(),
        path(&def_file),
        "-l".to_string(),
        path(import),
    ];
    let result = zig.run(parent, &args);
    let _ = std::fs::remove_file(&def_file);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_target_is_added_to_the_crate_s_own_toolchain() {
        let dir = tempfile::tempdir().unwrap();
        let said = || add_target("aarch64-linux-android", "native/x", dir.path());
        assert!(said().ends_with("`rustup target add aarch64-linux-android`"));
        std::fs::write(dir.path().join("rust-toolchain.toml"), "").unwrap();
        let own = said();
        assert!(
            own.contains("run in `") && own.contains("a toolchain of its own"),
            "{own}"
        );
    }

    #[test]
    fn the_shared_library_records_its_bundle_name() {
        let f = "libvelt_c_p__md.so";
        assert_eq!(
            link_args("x86_64-unknown-linux-gnu", f),
            ["-C", "link-arg=-Wl,-soname,libvelt_c_p__md.so"]
        );
        assert_eq!(
            link_args("aarch64-apple-darwin", "libvelt_c_p__md.dylib"),
            [
                "-C",
                "link-arg=-Wl,-install_name,@rpath/libvelt_c_p__md.dylib"
            ]
        );
        assert!(link_args("x86_64-pc-windows-msvc", "velt_c_p__md.dll").is_empty());
    }

    /// Nothing strips a crate's shared library for iOS after the linker.
    #[test]
    fn apple_s_linker_strips_for_ios() {
        for ios in ["aarch64-apple-ios-sim", "aarch64-apple-ios"] {
            let none = ["-C", "strip=none", "-C", "link-arg=-Wl,-S"];
            assert_eq!(strip_args(ios), none);
        }
        for other in ["aarch64-apple-darwin", "aarch64-linux-android"] {
            assert_eq!(strip_args(other), ["-C", "strip=debuginfo"]);
        }
    }

    /// The versions are asked where the crate is built, so its `rust-toolchain.toml` picks them.
    #[test]
    fn the_tool_versions_are_asked_in_the_crate_s_directory() {
        let dir = Path::new("native/md");
        for c in version_commands(dir) {
            assert_eq!(c.get_current_dir(), Some(dir), "{c:?}");
        }
    }

    /// The root crate's files, from the artifact with a `cdylib`; a path dependency outside
    /// `native/` is refused, a registry one is not the package's to ship.
    #[test]
    fn cargo_s_messages_give_the_library_and_its_local_crates() {
        let tmp = tempfile::tempdir().unwrap();
        let native = tmp.path().join("native");
        std::fs::create_dir_all(native.join("md")).unwrap();
        std::fs::create_dir_all(tmp.path().join("outside")).unwrap();
        let msg = |id: &str, manifest: &Path, kinds: &str, files: &str| {
            let manifest = manifest.display().to_string().replace('\\', "/");
            format!("{{\"reason\":\"compiler-artifact\",\"package_id\":\"{id}\",\"manifest_path\":\"{manifest}\",\"target\":{{\"crate_types\":{kinds}}},\"filenames\":{files}}}")
        };
        let md = native.join("md/Cargo.toml");
        std::fs::write(&md, "").unwrap();
        let stdout = [
            msg(
                "registry+https://github.com/rust-lang/crates.io-index#memchr@2.7.4",
                Path::new("/r/memchr/Cargo.toml"),
                "[\"lib\"]",
                "[\"/t/libmemchr.rlib\"]",
            ),
            "{\"reason\":\"compiler-message\"}".to_string(),
            msg(
                "path+file:///p/native/md#0.1.0",
                &md,
                "[\"cdylib\",\"staticlib\"]",
                "[\"/t/libmd.so\",\"/t/libmd.a\"]",
            ),
            "{\"reason\":\"build-finished\",\"success\":true}".to_string(),
        ]
        .join("\n");
        let files = artifacts(&stdout, &native, "native/md").unwrap();
        assert_eq!(
            files,
            [PathBuf::from("/t/libmd.so"), PathBuf::from("/t/libmd.a")]
        );

        let outside = tmp.path().join("outside/Cargo.toml");
        std::fs::write(&outside, "").unwrap();
        let stdout = format!(
            "{}\n{stdout}",
            msg("path+file:///p/outside#0.1.0", &outside, "[\"lib\"]", "[]")
        );
        let e = artifacts(&stdout, &native, "native/md").unwrap_err();
        assert!(e.contains("which is outside `native/`"), "{e}");
    }

    #[test]
    fn a_failure_shows_the_compiler_s_messages() {
        let stdout = "{\"reason\":\"compiler-message\",\"message\":{\"rendered\":\"error[E0425]: cannot find value `x`\"}}\nnot json\n";
        let e = compiler_errors(stdout, "error: could not compile `md`\n");
        assert_eq!(
            e,
            "error[E0425]: cannot find value `x`\nerror: could not compile `md`"
        );
    }
}
