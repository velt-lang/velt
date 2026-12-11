//! velt_support's archive, which every native program links (crates/velt_support/build.rs): it
//! has mimalloc and the compiler helpers a link has from nowhere else, and needs nothing of Rust's
//! std. A static musl program's only copy of the 128-bit helpers is this one: without them C code
//! that divides an `__int128`, and on arm64 musl's own `printf` and `strtod`, do not link.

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
    let mut wanted = vec!["mi_malloc", "mi_free", "mi_realloc_aligned", "__muloti4"];
    if cfg!(target_os = "linux") {
        // Signed 128-bit division, and arm64's `long double`.
        wanted.extend(["__divti3", "__modti3", "__addtf3", "__multf3", "__divtf3"]);
    }
    for name in wanted {
        assert!(defined.contains(name), "no {name} in the archive");
    }
    // Only Rust's std defines these.
    let rust: Vec<&String> = (needed.iter())
        .filter(|n| n.starts_with("rust_") || n.starts_with("_R"))
        .filter(|n| !defined.contains(*n))
        .collect();
    assert!(rust.is_empty(), "the archive needs {rust:?}");
}
