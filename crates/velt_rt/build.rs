//! Build script shared by `velt_rt` (the staticlib linked into programs) and `velt_rt_shared`
//! (the same sources as the shared library debug builds link): `velt_rt_shared` gets
//! `cfg(velt_rt_shared)`, and on macOS the install name `@rpath/libvelt_rt_shared.dylib` and the
//! exports of the mimalloc functions std's heap hooks call (`mimalloc_exports.txt`).

use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(velt_rt_shared)");
    if std::env::var("CARGO_PKG_NAME").as_deref() == Ok("velt_rt_shared") {
        shared_library();
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    println!(
        "cargo::rerun-if-changed={}",
        manifest.join("../velt_rt/build.rs").display()
    );
}

/// What the shared library's build gets (file docs).
fn shared_library() {
    println!("cargo::rustc-cfg=velt_rt_shared");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    // Executables linked against the dylib record its install name; rustc's default is the
    // absolute path it was built at, which a toolchain installed elsewhere does not have.
    // `@rpath/` makes them find it through the rpath `velt_link` gives them.
    println!("cargo::rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libvelt_rt_shared.dylib");
    // A debug program's heap hooks call this mimalloc: a static copy of its own, from the static
    // runtime, broke the link of a program with a C package dylib built by zig, which exports
    // `___dso_handle` (velt_link shared.rs `helpers_arg`). Exported beside rustc's own list.
    let list = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"))
        .join("../velt_rt/mimalloc_exports.txt");
    println!("cargo::rerun-if-changed={}", list.display());
    let text = std::fs::read_to_string(&list).expect("mimalloc_exports.txt");
    for name in mimalloc_exports(&text) {
        println!("cargo::rustc-cdylib-link-arg=-Wl,-exported_symbol,_{name}");
    }
}

/// The names of `mimalloc_exports.txt`: one per line, `#` lines and blank ones left out.
fn mimalloc_exports(text: &str) -> impl Iterator<Item = &str> {
    (text.lines().map(str::trim)).filter(|l| !l.is_empty() && !l.starts_with('#'))
}
