//! Makes the archive programs link (src/lib.rs): compiles mimalloc's C sources and the compiler
//! helpers programs need (`builtins`), then puts the archive in the target directory
//! (`target/<profile>/`, or `target/<triple>/<profile>/` with `--target`), where velt_link looks
//! for it. The helpers are LLVM's compiler-rt builtins, vendored in `compiler-rt/` (its
//! README.md), except where a program also needs the 128-bit float ones, which aren't vendored
//! yet: there they are the objects of the Rust toolchain's compiler_builtins. For a WebAssembly
//! target, compiler_builtins' objects alone, indexed by the toolchain's `llvm-ar`
//! (rust-toolchain.toml's `llvm-tools`): its programs allocate with wasi-libc's `malloc`.

use std::path::{Path, PathBuf};
use std::process::Command;

use object::read::archive::ArchiveFile;
use object::{BinaryFormat, Object, ObjectSection, ObjectSymbol};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=RUSTC");
    let made = match var("CARGO_CFG_TARGET_FAMILY") == "wasm" {
        true => make_wasm(),
        false => make(),
    };
    if let Err(e) = made {
        panic!("velt_support: {e}");
    }
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn make() -> Result<()> {
    let out = PathBuf::from(var("OUT_DIR"));
    let (objects, old) = builtins(&out)?;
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
    place(&out.join(made), &dir.join(name), &old)
}

/// The compiler-rt builtins a native program may call, all 128-bit integer helpers: LLVM calls
/// them for `i128` multiplication with overflow, division, shifts and conversions to and from
/// floats. MSVC targets get none: no program links one there (every golden's link map, debug and
/// release), and `__chkstk` is the CRT's. Linux on arm64 gets compiler_builtins' objects instead,
/// with the 128-bit float helpers musl's `printf` and `strtod` call.
const BUILTINS: &[&str] = &[
    "ashlti3.c",
    "ashrti3.c",
    "divti3.c",
    "fixdfti.c",
    "fixsfti.c",
    "fixunsdfti.c",
    "fixunssfti.c",
    "floattidf.c",
    "floattisf.c",
    "floatuntidf.c",
    "floatuntisf.c",
    "int_util.c",
    "lshrti3.c",
    "modti3.c",
    "muloti4.c",
    "multi3.c",
    "udivmodti4.c",
    "udivti3.c",
    "umodti3.c",
];

/// The objects of the compiler helpers for this target (see [`BUILTINS`]), and an input older
/// than this run for [`place`].
fn builtins(out: &Path) -> Result<(Vec<PathBuf>, PathBuf)> {
    let dir = PathBuf::from(var("CARGO_MANIFEST_DIR")).join("compiler-rt");
    println!("cargo::rerun-if-changed={}", dir.display());
    let license = dir.join("LICENSE.TXT");
    if var("CARGO_CFG_TARGET_ENV") == "msvc" {
        return Ok((vec![], license));
    }
    if var("CARGO_CFG_TARGET_ARCH") == "aarch64" && var("CARGO_CFG_TARGET_OS") == "linux" {
        let rlib = compiler_builtins(&var("TARGET"))?;
        println!("cargo::rerun-if-changed={}", rlib.display());
        let objects = extract(&rlib, &out.join("builtins"), false)?;
        return Ok((objects, rlib));
    }
    let mut build = cc::Build::new();
    build.include(&dir).opt_level(3).warnings(false);
    // As compiler-rt builds them: no calls the helpers would make to themselves, nothing
    // exported beyond the archive.
    for flag in [
        "-fno-builtin",
        "-fvisibility=hidden",
        "-fomit-frame-pointer",
    ] {
        build.flag_if_supported(flag);
    }
    build.define("VISIBILITY_HIDDEN", None);
    build.files(BUILTINS.iter().map(|f| dir.join(f)));
    Ok((build.try_compile_intermediates()?, license))
}

/// WebAssembly's archive: compiler_builtins' objects (what LLVM's code calls and wasi-libc lacks,
/// `__multi3`), indexed with `llvm-ar`, as `libvelt_support.a` in the target directory.
fn make_wasm() -> Result<()> {
    let out = PathBuf::from(var("OUT_DIR"));
    let builtins = compiler_builtins(&var("TARGET"))?;
    println!("cargo::rerun-if-changed={}", builtins.display());
    let objects_dir = out.join("builtins");
    let objects = extract(&builtins, &objects_dir, true)?;
    let made = out.join("libsupport.a");
    let _ = std::fs::remove_file(&made);
    // The objects by file name, from their directory: their full paths, about 400 of them,
    // pass Windows' limit on a command line (32,767 characters).
    let status = Command::new(llvm_ar()?)
        .current_dir(&objects_dir)
        .arg("rcs")
        .arg(&made)
        .args(objects.iter().filter_map(|o| o.file_name()))
        .status()?;
    if !status.success() {
        return Err(format!("llvm-ar failed ({status})").into());
    }
    let dir = (out.ancestors().nth(3)).ok_or("OUT_DIR is not in a target directory")?;
    place(&made, &dir.join("libvelt_support.a"), &builtins)
}

/// The Rust toolchain's `llvm-ar` (the `llvm-tools` component, for the host).
fn llvm_ar() -> Result<PathBuf> {
    let print = Command::new(var("RUSTC"))
        .args(["--print", "sysroot"])
        .output()?;
    let sysroot = String::from_utf8(print.stdout)?;
    let exe = if cfg!(windows) {
        "llvm-ar.exe"
    } else {
        "llvm-ar"
    };
    let path = Path::new(sysroot.trim())
        .join("lib/rustlib")
        .join(var("HOST"))
        .join("bin")
        .join(exe);
    match path.is_file() {
        true => Ok(path),
        false => Err(format!("no {} (rustup component add llvm-tools)", path.display()).into()),
    }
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

/// Writes the objects of `rlib` into `dir`, emptied first: their paths. Some name Rust's unwinding
/// personality (signed 128-bit division, f16 and f128 arithmetic), which only Rust's std defines.
/// No unwind passes their frames, so on Linux the reference becomes weak, and a link leaves it
/// null: a musl program has these functions from nowhere else (musl's own `printf` and `strtod`
/// call the f128 ones on arm64). On macOS those objects are left out: libSystem has the
/// functions, and arm64's `long double` is 64 bits. For WebAssembly (`wasm`), whose objects this
/// build doesn't read, every member but the metadata.
fn extract(rlib: &Path, dir: &Path, wasm: bool) -> Result<Vec<PathBuf>> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let data = std::fs::read(rlib)?;
    let mut out = vec![];
    for member in ArchiveFile::parse(&*data)?.members() {
        let member = member?;
        let mut bytes = member.data(&*data)?.to_vec();
        // The crate's metadata is no object.
        if String::from_utf8_lossy(member.name()).contains("rmeta") {
            continue;
        }
        if wasm {
            let path = dir.join(format!("builtins-{}.o", out.len()));
            std::fs::write(&path, &bytes)?;
            out.push(path);
            continue;
        }
        let Ok(object) = object::File::parse(&*bytes) else {
            continue;
        };
        let personality = (object.symbols())
            .find(|s| s.is_undefined() && s.name().is_ok_and(|n| n.ends_with(PERSONALITY)));
        if let Some(symbol) = personality {
            if object.format() != BinaryFormat::Elf {
                continue;
            }
            let at = binding_at(&object, symbol.index())?;
            bytes[at] = (bytes[at] & 0xf) | (object::elf::STB_WEAK << 4);
        }
        let path = dir.join(format!("builtins-{}.o", out.len()));
        std::fs::write(&path, &bytes)?;
        out.push(path);
    }
    if out.is_empty() {
        return Err(format!("no objects in {}", rlib.display()).into());
    }
    Ok(out)
}

const PERSONALITY: &str = "rust_eh_personality";

/// Where in the 64-bit ELF file of `object` the binding and type (`st_info`) of symbol `index` are.
fn binding_at(object: &object::File, index: object::SymbolIndex) -> Result<usize> {
    let table = object.section_by_name(".symtab").ok_or("no .symtab")?;
    let (start, _) = table.file_range().ok_or("an empty .symtab")?;
    let entry = std::mem::size_of::<object::elf::Sym64<object::LittleEndian>>();
    let info = 4; // after `st_name`
    Ok(usize::try_from(start)? + index.0 * entry + info)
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
