//! Makes the archive native programs link (src/lib.rs): compiles mimalloc's C sources and adds the
//! objects of the Rust toolchain's compiler_builtins, then puts the archive in the target
//! directory (`target/<profile>/`, or `target/<triple>/<profile>/` with `--target`), where
//! velt_link looks for it.

use std::path::{Path, PathBuf};
use std::process::Command;

use object::read::archive::ArchiveFile;
use object::{Object, ObjectSymbol};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=RUSTC");
    // `cargo check --target wasm32-…` of the workspace: no native program, no archive.
    if var("CARGO_CFG_TARGET_FAMILY") == "wasm" {
        return;
    }
    if let Err(e) = make() {
        panic!("velt_support: {e}");
    }
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn make() -> Result<()> {
    let out = PathBuf::from(var("OUT_DIR"));
    let builtins = compiler_builtins(&var("TARGET"))?;
    println!("cargo::rerun-if-changed={}", builtins.display());
    let objects = extract(&builtins, &out.join("builtins"))?;
    let mut build = mimalloc(&out)?;
    build.objects(&objects);
    // Not `velt_support`: a `rustc-link-lib` of the crate's own name. No Rust code links it.
    build.cargo_metadata(false);
    build.try_compile("support")?;
    let windows = var("CARGO_CFG_TARGET_ENV") == "msvc";
    let (made, name) = match windows {
        true => ("support.lib", "velt_support.lib"),
        false => ("libsupport.a", "libvelt_support.a"),
    };
    // `<target>/<profile>/build/velt_support-<hash>/out`.
    let dir = (out.ancestors().nth(3)).ok_or("OUT_DIR is not in a target directory")?;
    place(&out.join(made), &dir.join(name), &builtins)
}

/// mimalloc's build: libmimalloc-sys's, whose flags these are, optimized in every profile.
fn mimalloc(out: &Path) -> Result<cc::Build> {
    let include = PathBuf::from(var("DEP_MIMALLOC_INCLUDE_DIR"));
    let src = include.join("../src");
    let source = src.join("static.c");
    let mut build = cc::Build::new();
    build.include(&include).include(&src).opt_level(3);
    for (name, value) in [("MI_DEBUG", Some("0")), ("MI_BUILD_RELEASE", None)] {
        build.define(name, value);
    }
    build.define("NDEBUG", None).warnings(false);
    if var("CARGO_CFG_TARGET_ENV") == "msvc" {
        // The C++ atomics path, as libmimalloc-sys builds it.
        let wrapper = out.join("mimalloc-static.cc");
        let path = source.to_string_lossy().replace('\\', "/");
        std::fs::write(&wrapper, format!("#include \"{path}\"\n"))?;
        build.cpp(true).std("c++17").file(wrapper);
        build.flag_if_supported("/Zc:__cplusplus");
    } else {
        build.file(source);
        build.flag_if_supported("-Wno-error=date-time");
        // Programs are executables, and `velt dev`'s library takes `velt`'s mimalloc.
        build.flag_if_supported("-ftls-model=initial-exec");
    }
    if var("CARGO_CFG_TARGET_OS") == "macos" {
        // mimalloc's destructor, which clang would otherwise register with
        // `__cxa_atexit(…, &__dso_handle)`: ld bound that to the `___dso_handle` a zig-built C
        // package dylib exports, and could not reach it.
        build.flag("-fno-register-global-dtors-with-atexit");
    }
    Ok(build)
}

/// The Rust toolchain's compiler_builtins for `target`.
fn compiler_builtins(target: &str) -> Result<PathBuf> {
    let print = Command::new(var("RUSTC"))
        .args(["--print", "sysroot"])
        .output()?;
    let sysroot = String::from_utf8(print.stdout)?;
    let dir = Path::new(sysroot.trim()).join(format!("lib/rustlib/{target}/lib"));
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("libcompiler_builtins-") && name.ends_with(".rlib") {
            return Ok(path);
        }
    }
    Err(format!("no compiler_builtins in {}", dir.display()).into())
}

/// Writes the objects of `rlib` into `dir`, emptied first: their paths. Not those that name
/// Rust's unwinding personality (signed 128-bit division, f128 arithmetic): only Rust's std
/// defines it, and libgcc and macOS's libSystem have these functions.
fn extract(rlib: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let data = std::fs::read(rlib)?;
    let mut out = vec![];
    for member in ArchiveFile::parse(&*data)?.members() {
        let member = member?;
        let bytes = member.data(&*data)?;
        // The crate's metadata is no object.
        let Ok(object) = object::File::parse(bytes) else {
            continue;
        };
        if String::from_utf8_lossy(member.name()).contains("rmeta") {
            continue;
        }
        let personality = (object.symbols()).any(|s| {
            s.is_undefined() && s.name().is_ok_and(|n| n.ends_with("rust_eh_personality"))
        });
        if personality {
            continue;
        }
        let path = dir.join(format!("builtins-{}.o", out.len()));
        std::fs::write(&path, bytes)?;
        out.push(path);
    }
    if out.is_empty() {
        return Err(format!("no objects in {}", rlib.display()).into());
    }
    Ok(out)
}

/// Puts the archive `made` at `to`, unless it is there, through a rename, as a link may be reading
/// it. Cargo runs this again when the file is gone (a build cache that keeps only the `build`
/// directory): it is watched, with the time of `old`, an input older than this run, since a file
/// newer than the run would make it run again every time.
fn place(made: &Path, to: &Path, old: &Path) -> Result<()> {
    println!("cargo::rerun-if-changed={}", to.display());
    let bytes = std::fs::read(made)?;
    if std::fs::read(to).is_ok_and(|had| had == bytes) {
        return Ok(());
    }
    let tmp = to.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, &bytes)?;
    let time = std::fs::metadata(old)?.modified()?;
    std::fs::File::options()
        .write(true)
        .open(&tmp)?
        .set_modified(time)?;
    std::fs::rename(&tmp, to).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(())
}
