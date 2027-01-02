//! velt_support's archive, which every native program links (crates/velt_support/build.rs): it
//! has mimalloc and the compiler helpers a link has from nowhere else, and needs nothing of Rust's
//! std. A static musl program's only copy of the 128-bit helpers is this one: without them C code
//! that divides an `__int128`, and on arm64 musl's own `printf` and `strtod`, do not link. MSVC's
//! has mimalloc alone: no program there calls a compiler helper. macOS's also has what C code calls
//! for `@available`, and is built for the oldest macOS programs run on.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use object::read::archive::ArchiveFile;
use object::{Object, ObjectSymbol};

/// The host's archive, beside `velt`.
fn archive() -> PathBuf {
    let velt = Path::new(env!("CARGO_BIN_EXE_velt"));
    velt.with_file_name(velt_link::runtime_lib_name(&velt_link::host_triple()))
}

/// The archive's symbols: those it defines, and those a member needs (a weak reference isn't
/// needed). Without Mach-O's leading `_`.
fn symbols() -> (BTreeSet<String>, BTreeSet<String>) {
    let path = archive();
    let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (mut defined, mut needed) = (BTreeSet::new(), BTreeSet::new());
    for member in ArchiveFile::parse(&*data).unwrap().members() {
        let member = member.unwrap();
        let Ok(object) = object::File::parse(member.data(&*data).unwrap()) else {
            continue;
        };
        for s in object.symbols().filter(|s| s.is_global()) {
            let name = s.name().unwrap();
            let name = match cfg!(target_os = "macos") {
                true => name.strip_prefix('_').unwrap_or(name),
                false => name,
            };
            if s.is_undefined() && !s.is_weak() {
                needed.insert(name.to_string());
            } else if !s.is_undefined() {
                defined.insert(name.to_string());
            }
        }
    }
    (defined, needed)
}

#[test]
fn the_archive_has_the_allocator_and_the_compiler_helpers() {
    let (defined, needed) = symbols();
    let mut wanted = vec!["mi_malloc", "mi_free", "mi_realloc_aligned"];
    if !cfg!(target_env = "msvc") {
        // 128-bit multiplication with overflow and signed division.
        wanted.extend(["__muloti4", "__divti3", "__modti3"]);
    }
    if cfg!(target_os = "macos") {
        wanted.push("__isPlatformVersionAtLeast");
    }
    if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        // arm64's `long double`, and the outline-atomics helpers LLVM's code calls (one object of
        // `aarch64/lse.S` each: every size and ordering) with the flag their constructor sets.
        wanted.extend(["__addtf3", "__multf3", "__divtf3"]);
        wanted.extend([
            "__aarch64_cas1_relax",
            "__aarch64_cas8_acq_rel",
            "__aarch64_cas16_sync",
            "__aarch64_swp2_acq",
            "__aarch64_ldadd4_rel",
            "__aarch64_ldadd8_relax",
            "__aarch64_ldclr8_acq_rel",
            "__aarch64_ldeor1_sync",
            "__aarch64_ldset4_acq",
            "__aarch64_have_lse_atomics",
        ]);
    }
    for name in wanted {
        assert!(defined.contains(name), "no {name} in the archive");
    }
    if cfg!(target_env = "msvc") {
        // No program links a compiler helper there (build.rs `BUILTINS`).
        let helpers: Vec<&String> = (defined.iter())
            .filter(|n| n.starts_with("__") && (n.ends_with("ti3") || n.ends_with("ti4")))
            .collect();
        assert!(helpers.is_empty(), "MSVC's archive has {helpers:?}");
    }
    // Only Rust's std defines these.
    let rust: Vec<&String> = (needed.iter())
        .filter(|n| n.starts_with("rust_") || n.starts_with("_R"))
        .filter(|n| !defined.contains(*n))
        .collect();
    assert!(rust.is_empty(), "the archive needs {rust:?}");
}

/// C code that asks which macOS it runs on, as a package's may: the call clang makes for it is
/// the archive's in a link with the bundled linker, which has none of clang's libraries. The
/// system's version is over 11.0 and under 99.0.
#[cfg(target_os = "macos")]
#[test]
fn c_code_that_asks_for_the_macos_version_links_with_the_bundled_linker() {
    const SOURCE: &str = "int main(void) {\n  int old = 0, future = 0;\n  \
        if (__builtin_available(macOS 11.1, *)) old = 1;\n  \
        if (__builtin_available(macOS 99.0, *)) future = 1;\n  \
        return old && !future ? 42 : 1;\n}\n";
    let Some(lld) = velt_link::bundled::find_lld() else {
        eprintln!("skipped: no rust-lld");
        return;
    };
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    std::fs::write(dir.join("main.c"), SOURCE).unwrap();
    let made = std::process::Command::new("cc")
        .args(["-c", "-mmacosx-version-min=11.0", "main.c", "-o", "main.o"])
        .current_dir(dir)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    let object = std::fs::read(dir.join("main.o")).unwrap();
    let calls = (object::File::parse(&*object).unwrap().symbols())
        .any(|s| s.is_undefined() && s.name() == Ok("___isPlatformVersionAtLeast"));
    assert!(calls, "clang asks for the version in another way");

    let triple = velt_link::host_triple();
    let kit_dir = dir.join("kit");
    velt_link::kit::build::build(&velt_link::kit::build::Options {
        target: &triple,
        out: &kit_dir,
        lld: &lld,
        cc: velt_link::kit::build::c_compiler(),
        runtime: None,
    })
    .unwrap_or_else(|e| panic!("kit build failed:\n{e}"));
    let bundled = velt_link::bundled::Bundled {
        lld,
        kit: velt_link::kit::Kit::open(&kit_dir, &triple).unwrap(),
    };
    let exe = dir.join("prog");
    let request = velt_link::LinkRequest {
        target: &triple,
        objects: &[dir.join("main.o")],
        runtime_lib: &archive(),
        output: &exe,
        release: true,
        native: &[],
        c_libs: &[],
        library: None,
    };
    velt_link::link_bundled(&request, &bundled).unwrap_or_else(|e| panic!("the link failed:\n{e}"));
    let ran = std::process::Command::new(&exe).status().unwrap();
    assert_eq!(ran.code(), Some(42));
}

/// Every object of the archive is for the oldest macOS programs run on (velt_link's
/// `macos_min_version`), whichever SDK it was built with.
#[cfg(target_os = "macos")]
#[test]
fn the_archive_is_for_the_oldest_macos_programs_run_on() {
    use object::macho::{VersionMinCommand, LC_VERSION_MIN_MACOSX};
    use object::read::macho::MachOFile64;
    use object::Endianness;

    if std::env::var_os("MACOSX_DEPLOYMENT_TARGET").is_some() {
        eprintln!("skipped: the archive is for $MACOSX_DEPLOYMENT_TARGET");
        return;
    }
    let oldest = match cfg!(target_arch = "x86_64") {
        true => (10, 12),
        false => (11, 0),
    };
    let data = std::fs::read(archive()).unwrap();
    let mut objects = 0;
    for member in ArchiveFile::parse(&*data).unwrap().members() {
        let member = member.unwrap();
        let bytes = member.data(&*data).unwrap();
        let Ok(object) = MachOFile64::<Endianness>::parse(bytes) else {
            continue;
        };
        let e = object.endian();
        let mut version = None;
        let mut commands = object.macho_load_commands().unwrap();
        while let Some(command) = commands.next().unwrap() {
            if let Some(build) = command.build_version().unwrap() {
                version = Some(build.minos.get(e));
            } else if command.cmd() == LC_VERSION_MIN_MACOSX {
                let min = command.data::<VersionMinCommand<Endianness>>().unwrap();
                version = Some(min.version.get(e));
            }
        }
        let version = version.map(|v| (v >> 16, v >> 8 & 0xff));
        let name = String::from_utf8_lossy(member.name());
        assert_eq!(version, Some(oldest), "{name}");
        objects += 1;
    }
    assert!(objects > 10, "{objects} objects");
}

#[cfg(target_os = "macos")]
mod test_dir;
