//! velt_support's archive, which every native program links (crates/velt_support/build.rs): it
//! has mimalloc and the compiler helpers a link has from nowhere else, and needs nothing of Rust's
//! std. A static musl program's only copy of the 128-bit helpers is this one: without them C code
//! that divides an `__int128`, and on arm64 musl's own `printf` and `strtod`, do not link. MSVC's
//! has mimalloc alone: no program there calls a compiler helper.

use std::collections::BTreeSet;

use object::read::archive::ArchiveFile;
use object::{Object, ObjectSymbol};

/// The archive's symbols: those it defines, and those a member needs (a weak reference isn't
/// needed). Without Mach-O's leading `_`.
fn symbols() -> (BTreeSet<String>, BTreeSet<String>) {
    let velt = std::path::Path::new(env!("CARGO_BIN_EXE_velt"));
    let name = velt_link::runtime_lib_name(&velt_link::host_triple());
    let path = velt.with_file_name(name);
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
