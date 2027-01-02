//! Makes the archive programs link (src/lib.rs): compiles mimalloc's C sources and the compiler
//! helpers programs need (`builtins`), then puts the archive in the target directory
//! (`target/<profile>/`, or `target/<triple>/<profile>/` with `--target`), where velt_link looks
//! for it. The helpers are LLVM's compiler-rt builtins, vendored in `compiler-rt/` (its
//! README.md). For a WebAssembly target, the helpers alone, compiled by clang and indexed by the
//! toolchain's `llvm-ar` (rust-toolchain.toml's `llvm-tools`): its programs allocate with
//! wasi-libc's `malloc`.

use std::path::{Path, PathBuf};
use std::process::Command;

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
    let (mut objects, old) = builtins(&out)?;
    if var("CARGO_CFG_TARGET_OS") == "android" {
        objects.extend(unwinder()?);
    }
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

/// The compiler-rt builtins a native program may call: the 128-bit integer helpers, which LLVM
/// calls for `i128` multiplication with overflow, division, shifts and conversions to and from
/// floats, and `__popcountdi2`, which gcc calls for mimalloc's `__builtin_popcountll` on x86-64
/// without `popcnt` (the musl target's archive, compiled with musl-gcc, links no libgcc). MSVC
/// targets get none: no program links one there (every golden's link map, debug and release),
/// and `__chkstk` is the CRT's. macOS and Linux on arm64 get more ([`builtins`],
/// [`aarch64_linux`]).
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
    "popcountdi2.c",
    "udivmodti4.c",
    "udivti3.c",
    "umodti3.c",
];

/// The objects of the compiler helpers for this target (see [`BUILTINS`]), and an input older
/// than this run for [`place`]. macOS and iOS add what C and Objective-C code calls for `@available`
/// and `__builtin_available` (`__isPlatformVersionAtLeast`): `cc` links clang's own copy, which
/// a link with the bundled lld hasn't.
fn builtins(out: &Path) -> Result<(Vec<PathBuf>, PathBuf)> {
    let dir = PathBuf::from(var("CARGO_MANIFEST_DIR")).join("compiler-rt");
    println!("cargo::rerun-if-changed={}", dir.display());
    let license = dir.join("LICENSE.TXT");
    if var("CARGO_CFG_TARGET_ENV") == "msvc" {
        return Ok((vec![], license));
    }
    let mut build = helpers_build(&dir);
    build.files(BUILTINS.iter().map(|f| dir.join(f)));
    match var("CARGO_CFG_TARGET_OS").as_str() {
        "macos" | "ios" => _ = build.file(dir.join("os_version_check.c")),
        "linux" | "android" if var("CARGO_CFG_TARGET_ARCH") == "aarch64" => {
            aarch64_linux(&mut build, &dir, out)?;
        }
        _ => {}
    }
    Ok((build.try_compile_intermediates()?, license))
}

/// Linux on arm64 adds to [`BUILTINS`]: the outline-atomics helpers (`__aarch64_cas4_acq` and its
/// like), which LLVM's code calls there (`-moutline-atomics`, velt_codegen_llvm target.rs), with
/// `__aarch64_have_lse_atomics`, which they read and a constructor sets from the CPU's `AT_HWCAP`
/// (`cpu_model/aarch64.c` without function multiversioning, which nothing calls); and [`F128`],
/// as `long double` is 128 bits there and musl's `printf` and `strtod` call those helpers, with
/// arm64's own `fp_mode.c`, which reads the rounding mode from `FPCR`.
fn aarch64_linux(build: &mut cc::Build, dir: &Path, out: &Path) -> Result<()> {
    let f128 = F128.iter().map(|&f| match f {
        "fp_mode.c" => dir.join("aarch64/fp_mode.c"),
        f => dir.join(f),
    });
    build.files(f128);
    build.file(dir.join("cpu_model/aarch64.c"));
    build.define("DISABLE_AARCH64_FMV", None);
    // Every assembler that targets arm64 Linux today knows the LSE instructions.
    build.define("HAS_ASM_LSE", None);
    // `aarch64/lse.S` makes one helper per build, chosen by macros, as compiler-rt's CMake
    // compiles it: compare-and-swap of 1 to 16 bytes, the others of 1 to 8, each in the five
    // orderings (`_relax`, `_acq`, `_rel`, `_acq_rel`, `_sync`). A file per helper defines them.
    let lse = out.join("lse");
    std::fs::create_dir_all(&lse)?;
    for (op, sizes) in [
        ("cas", &[1, 2, 4, 8, 16][..]),
        ("swp", &[1, 2, 4, 8]),
        ("ldadd", &[1, 2, 4, 8]),
        ("ldclr", &[1, 2, 4, 8]),
        ("ldeor", &[1, 2, 4, 8]),
        ("ldset", &[1, 2, 4, 8]),
    ] {
        for size in sizes {
            for model in 1..=5 {
                let file = lse.join(format!("{op}{size}_{model}.S"));
                let text = format!(
                    "#define L_{op}\n#define SIZE {size}\n#define MODEL {model}\n#include \"aarch64/lse.S\"\n"
                );
                if std::fs::read_to_string(&file).ok().as_deref() != Some(&text) {
                    std::fs::write(&file, text)?;
                }
                build.file(file);
            }
        }
    }
    Ok(())
}

/// The 128-bit float helpers (`long double` on WebAssembly and on Linux arm64), which wasi-libc's
/// and musl's `printf` and `strtod` call, and the rounding mode they read (`fp_mode.c`).
const F128: &[&str] = &[
    "addtf3.c",
    "comparetf2.c",
    "divtf3.c",
    "extenddftf2.c",
    "extendsftf2.c",
    "fixtfdi.c",
    "fixtfsi.c",
    "fixunstfdi.c",
    "fixunstfsi.c",
    "floatditf.c",
    "floatsitf.c",
    "floatunditf.c",
    "floatunsitf.c",
    "fp_mode.c",
    "multf3.c",
    "subtf3.c",
    "trunctfdf2.c",
    "trunctfsf2.c",
];

/// A build of C sources. For macOS they are compiled for the oldest version programs run on
/// (velt_link's `macos_min_version`), unless `$MACOSX_DEPLOYMENT_TARGET` says another: without
/// it cc takes the version of the SDK, and clang may then use what only that macOS has. For iOS
/// the same with its own variable and oldest version (velt_common's `target::IOS_OLDEST`).
fn c_build() -> cc::Build {
    let mut build = cc::Build::new();
    let arch = var("CARGO_CFG_TARGET_ARCH");
    let (variable, oldest) = match var("CARGO_CFG_TARGET_OS").as_str() {
        "macos" if arch == "x86_64" => ("MACOSX_DEPLOYMENT_TARGET", "10.12"),
        "macos" => ("MACOSX_DEPLOYMENT_TARGET", "11.0"),
        "ios" => ("IPHONEOS_DEPLOYMENT_TARGET", "17.4"),
        _ => return build,
    };
    println!("cargo::rerun-if-env-changed={variable}");
    if var(variable).is_empty() {
        build.env(variable, oldest);
    }
    build
}

/// A build of compiler-rt's files in `dir`, as compiler-rt builds them: optimized, no calls the
/// helpers would make to themselves, nothing exported beyond the archive.
fn helpers_build(dir: &Path) -> cc::Build {
    let mut build = c_build();
    build.include(dir).opt_level(3).warnings(false);
    for flag in [
        "-fno-builtin",
        "-fvisibility=hidden",
        "-fomit-frame-pointer",
    ] {
        build.flag_if_supported(flag);
    }
    build.define("VISIBILITY_HIDDEN", None);
    build
}

/// Android's unwinder: LLVM's libunwind, as the NDK links into a program too. bionic exports one from
/// API level 30 on, and programs run on 29. Its source is the Rust toolchain's (the `rust-src`
/// component), which Rust's own unwinder for musl is built from.
fn unwinder() -> Result<Vec<PathBuf>> {
    let dir = rust_sysroot()?.join("lib/rustlib/src/rust/src/llvm-project/libunwind");
    if !dir.is_dir() {
        return Err(format!("no {} (rustup component add rust-src)", dir.display()).into());
    }
    let build = || {
        let mut build = c_build();
        build
            .include(dir.join("include"))
            .opt_level(3)
            .warnings(false);
        for flag in [
            "-funwind-tables",
            "-ffunction-sections",
            "-fvisibility=hidden",
        ] {
            build.flag(flag);
        }
        // Names of its own stay in the program; only this processor's registers; no logging.
        for name in [
            "_LIBUNWIND_HIDE_SYMBOLS",
            "_LIBUNWIND_IS_NATIVE_ONLY",
            "NDEBUG",
        ] {
            build.define(name, None);
        }
        build
    };
    let src = |names: &[&str]| -> Vec<PathBuf> {
        let src = dir.join("src");
        names.iter().map(|n| src.join(n)).collect()
    };
    let mut c = build();
    // An exception passes through these.
    c.std("c99").flag("-fexceptions");
    c.files(src(&["UnwindLevel1.c", "UnwindLevel1-gcc-ext.c"]));
    let mut asm = build();
    asm.files(src(&["UnwindRegistersRestore.S", "UnwindRegistersSave.S"]));
    let mut cpp = build();
    cpp.cpp(true).std("c++17");
    // No C++ library: its code uses none, nor exceptions of its own.
    for flag in ["-nostdinc++", "-fno-exceptions", "-fno-rtti"] {
        cpp.flag(flag);
    }
    cpp.files(src(&["libunwind.cpp"]));
    let mut objects = vec![];
    for part in [c, asm, cpp] {
        objects.extend(part.try_compile_intermediates()?);
    }
    Ok(objects)
}

/// WebAssembly's archive: compiler-rt's 128-bit integer and float helpers (what LLVM's code and
/// wasi-libc call and wasi-libc lacks), indexed with `llvm-ar`, as `libvelt_support.a` in the
/// target directory.
fn make_wasm() -> Result<()> {
    let out = PathBuf::from(var("OUT_DIR"));
    let dir = PathBuf::from(var("CARGO_MANIFEST_DIR")).join("compiler-rt");
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut build = helpers_build(&dir);
    wasm_compiler(&mut build)?;
    // No C library's headers: clang's own (`<limits.h>`, `<stdint.h>`, `<float.h>`) are enough.
    build.flag("-ffreestanding");
    build.files(BUILTINS.iter().chain(F128).map(|f| dir.join(f)));
    let objects = build.try_compile_intermediates()?;
    let made = out.join("libsupport.a");
    let _ = std::fs::remove_file(&made);
    let status = Command::new(llvm_ar()?)
        .arg("rcs")
        .arg(&made)
        .args(&objects)
        .status()?;
    if !status.success() {
        return Err(format!("llvm-ar failed ({status})").into());
    }
    let dir_out = (out.ancestors().nth(3)).ok_or("OUT_DIR is not in a target directory")?;
    place(
        &made,
        &dir_out.join("libvelt_support.a"),
        &dir.join("LICENSE.TXT"),
    )
}

/// The C compiler for WebAssembly: the one named for the target (`CC_<target>`), else the first
/// clang that has the WebAssembly backend: `$VELT_CLANG`, `$CC`, `clang` on the PATH, an LLVM
/// install's (Windows, Homebrew's newest first). Apple's clang has no WebAssembly backend, a
/// global `CC` is often the host's gcc, and on Windows LLVM's clang is often not on the PATH.
fn wasm_compiler(build: &mut cc::Build) -> Result<()> {
    let target = var("TARGET");
    let named = [
        format!("CC_{target}"),
        format!("CC_{}", target.replace('-', "_")),
    ];
    for name in named.iter().map(String::as_str).chain(["CC", "VELT_CLANG"]) {
        println!("cargo::rerun-if-env-changed={name}");
    }
    if named.iter().any(|v| std::env::var_os(v).is_some()) {
        return Ok(());
    }
    let mut candidates: Vec<PathBuf> = ["VELT_CLANG", "CC"]
        .into_iter()
        .filter_map(std::env::var_os)
        .filter(|c| !c.is_empty())
        .map(PathBuf::from)
        .collect();
    candidates.push("clang".into());
    candidates.push("C:/Program Files/LLVM/bin/clang.exe".into());
    for prefix in ["/opt/homebrew/opt", "/usr/local/opt"] {
        let Ok(entries) = std::fs::read_dir(prefix) else {
            continue;
        };
        let mut kegs: Vec<(u32, PathBuf)> = (entries.flatten())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let version = match name.strip_prefix("llvm")? {
                    // `llvm` is Homebrew's newest.
                    "" => u32::MAX,
                    v => v.strip_prefix('@')?.parse().ok()?,
                };
                Some((version, e.path().join("bin/clang")))
            })
            .collect();
        kegs.sort_by_key(|k| std::cmp::Reverse(k.0));
        candidates.extend(kegs.into_iter().map(|(_, clang)| clang));
    }
    let has_wasm = |clang: &Path| {
        Command::new(clang)
            .arg("-print-targets")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("wasm32"))
    };
    match candidates.into_iter().find(|c| has_wasm(c)) {
        Some(clang) => {
            build.compiler(clang);
            Ok(())
        }
        None => Err(format!(
            "no clang with the WebAssembly backend to compile compiler-rt's helpers for {target}: \
             set $VELT_CLANG or CC_{} to one (LLVM's clang, not Apple's)",
            target.replace('-', "_")
        )
        .into()),
    }
}

fn rust_sysroot() -> Result<PathBuf> {
    let print = Command::new(var("RUSTC"))
        .args(["--print", "sysroot"])
        .output()?;
    Ok(PathBuf::from(String::from_utf8(print.stdout)?.trim()))
}

/// The Rust toolchain's `llvm-ar` (the `llvm-tools` component, for the host).
fn llvm_ar() -> Result<PathBuf> {
    let exe = if cfg!(windows) {
        "llvm-ar.exe"
    } else {
        "llvm-ar"
    };
    let path = rust_sysroot()?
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
    let mut build = c_build();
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
        // Programs are executables, and `velt dev`'s library takes `velt`'s mimalloc. Android's
        // archive goes into an app's library too, which its loader refuses with this model (it has
        // no room for such thread data once a process runs); in a program the linker makes the
        // general one the same code.
        if var("CARGO_CFG_TARGET_OS") != "android" {
            build.flag_if_supported("-ftls-model=initial-exec");
        }
    }
    if var("CARGO_CFG_TARGET_VENDOR") == "apple" {
        // mimalloc's destructor, which clang would otherwise register with
        // `__cxa_atexit(…, &__dso_handle)`: ld bound that to the `___dso_handle` a zig-built C
        // package dylib exports, and could not reach it.
        build.flag("-fno-register-global-dtors-with-atexit");
    }
    Ok(build)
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
