//! C calls on `wasm32-wasip1` (docs/internals/design/wasi-libc.md): std may call the C library
//! `c`, which is wasi-libc, with C's 32-bit `size_t`. Anyone else's C call is refused there.

use std::path::Path;

use velt_common::SourceMap;
use velt_sema::hir;

use crate::vir::{self, Ty};
use crate::LowerOptions;

/// `src` (the root module) loaded with the real std for `target` and checked, with its source
/// map, so that lowering can tell std's declarations from the program's. std's `#name` imports
/// pick `target`'s variants, as a build for it does: a test lowering for another target than the
/// machine it runs on would otherwise lower this machine's std (on Linux, `#fd-system`'s
/// linux.velt, which never reaches darwin.velt's `fcntl`).
pub(super) fn check_for(src: &str, target: &str) -> (hir::Program, SourceMap) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sm = SourceMap::new();
    let mut diags = vec![];
    let opts = velt_loader::LoadOptions {
        std_root: Some(std_root()),
        root_source: Some(src.to_string()),
        target: Some(target.to_string()),
        ..Default::default()
    };
    let root = manifest.join("src/tests/main.velt");
    let loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags)
        .unwrap_or_else(|e| panic!("load: {e}"));
    assert!(diags.iter().all(|d| !d.is_error()), "load:\n{diags:#?}");
    let (program, diags) = velt_sema::check(&loaded.modules, loaded.root);
    (program.unwrap_or_else(|| panic!("check:\n{diags:#?}")), sm)
}

/// The std root, as the loader spells the paths of the files it reaches through `#name`
/// imports (resolved, with no `..`): lowering tells std's files by this prefix.
pub(super) fn std_root() -> std::path::PathBuf {
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    std.canonicalize().unwrap_or(std)
}

fn lower_for(src: &str, target: &str) -> Result<vir::Program, String> {
    let (p, sm) = check_for(src, target);
    lower_checked_for(&p, &sm, target)
}

/// `p` lowered for `target`, or its errors, one per line (message; notes).
pub(super) fn lower_checked_for(
    p: &hir::Program,
    sm: &SourceMap,
    target: &str,
) -> Result<vir::Program, String> {
    let std = std_root();
    let opts = LowerOptions {
        source_map: Some(sm),
        std_root: Some(&std),
        target: Some(target),
        ..Default::default()
    };
    crate::lower_checked(p, &opts).map_err(|ds| {
        ds.iter()
            .map(|d| format!("{}; {}", d.message, d.notes.join("; ")))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn extern_sig(v: &vir::Program, symbol: &str) -> (Vec<Ty>, Ty) {
    let x = (v.externs.iter())
        .find(|x| x.symbol == symbol)
        .unwrap_or_else(|| panic!("no extern `{symbol}`"));
    (x.params.clone(), x.ret)
}

/// std's `readCString` calls libc's `strlen` and `memcpy`.
const STD_CALLS: &str = "import { Ptr, readCString } from \"velt/ffi\";\n\
    function main() {\n  // SAFETY: a test of lowering only; never run.\n  \
    console.log(unsafe { readCString(Ptr.at<u8>(8)) });\n}\n";

#[test]
fn std_calls_wasi_libc_with_32_bit_size_t() {
    let v = lower_for(STD_CALLS, "wasm32-wasip1").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(extern_sig(&v, "strlen"), (vec![Ty::Ptr], Ty::U32));
    assert_eq!(
        extern_sig(&v, "memcpy"),
        (vec![Ty::Ptr, Ty::Ptr, Ty::U32], Ty::Ptr)
    );
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    // A native target keeps `size_t` 64 bits wide.
    let v = lower_for(STD_CALLS, "aarch64-apple-darwin").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(extern_sig(&v, "strlen"), (vec![Ty::Ptr], Ty::U64));
}

#[test]
fn std_c_calls_are_refused_on_the_js_host() {
    let e = lower_for(STD_CALLS, "wasm32-unknown-unknown").unwrap_err();
    assert!(
        e.contains("is not available on wasm32-unknown-unknown"),
        "{e}"
    );
    assert!(e.contains("the JS host has no C library"), "{e}");
}

/// Outside std (a package's declarations, unchecked against WASI's headers), and for any library
/// but `c`, the call is refused on wasm32-wasip1.
#[test]
fn other_c_calls_are_refused_on_wasip1() {
    let own = "declare c(\"c\") function abs(x: i32): i32;\n\
        function main() {\n  // SAFETY: none needed.\n  console.log(unsafe { abs(-1) });\n}\n";
    let e = lower_for(own, "wasm32-wasip1").unwrap_err();
    assert!(
        e.contains("C function `abs` is not available on wasm32-wasip1")
            && e.contains("C functions in packages need a native target on wasm32-wasip1"),
        "{e}"
    );
    let other = own.replace("c(\"c\")", "c(\"z\")");
    let e = lower_for(&other, "wasm32-wasip1").unwrap_err();
    assert!(e.contains("`z` has no library on wasm32-wasip1"), "{e}");
}

/// What a program reads and changes of its process: the environment (std checks each name against
/// velt's two variables, std/process/env_hidden.velt), its arguments and `process.exit` (which
/// reads `VELT_RC_STATS`).
const PROCESS: &str = "import { envAll, removeEnv, setEnv } from \"velt/process\";\n\
    function main() {\n  \
    console.log(process.env.HOME ?? \"none\", process.argv.length);\n  \
    setEnv(\"VELT_SCRIPT\", \"x\");\n  \
    removeEnv(\"VELT_ARGV\");\n  \
    console.log(Object.keys(envAll()).length >= 0);\n  \
    setTimeout(() => process.exit(3), 1);\n}\n";

#[test]
fn the_process_lowers_for_the_js_host_without_the_c_library() {
    // A C function would be an error here ("... is not available on wasm32-unknown-unknown").
    lower_for(PROCESS, "wasm32-unknown-unknown").unwrap_or_else(|e| panic!("{e}"));
    lower_for(PROCESS, "wasm32-wasip1").unwrap_or_else(|e| panic!("{e}"));
}

/// A `Mutex` and an `RwLock`, whose std hooks (mutex_slow.velt, which imports read mode) bring in
/// a thread's reader record. Its call at a thread's end is an `@export` on native targets only
/// (`#rw-end`): WebAssembly, with no C callers, loads no export.
const LOCKS: &str = "class R {\n  hits = 1;\n}\n\
    function main() {\n  const m = shared(new Mutex<number>(1));\n  \
    const rw = shared(new RwLock<R>(new R()));\n  \
    rw.write((r) => { r.hits = r.hits + 1; });\n  \
    console.log(m.with((v) => v + 1), rw.read((r) => r.hits));\n}\n";

#[test]
fn the_locks_lower_for_webassembly_without_a_c_export() {
    for target in ["wasm32-wasip1", "wasm32-unknown-unknown"] {
        let v = lower_for(LOCKS, target).unwrap_or_else(|e| panic!("{target}: {e}"));
        if let Err(errs) = crate::verify(&v) {
            panic!("{target}: verify failed:\n{}", errs.join("\n"));
        }
    }
    // A native target exports the call.
    let v = lower_for(LOCKS, "x86_64-unknown-linux-gnu").unwrap_or_else(|e| panic!("{e}"));
    assert!(
        v.funcs.iter().any(|f| f.symbol == "std_rw_thread_end"),
        "no std_rw_thread_end on Linux"
    );
}

/// A `WeakMap` and a `WeakRef`, whose weak core (weak_mem.velt) takes its memory from `#weak-os`:
/// on a JS host the runtime's blocks (weak_os_js.velt), not the C library it lacks (#4478).
const WEAK: &str = "const o = { a: 1 };\nconst w = new WeakRef(o);\n\
    const m = new WeakMap<object, number>();\nm.set(o, 2);\n\
    console.log(w.deref() !== undefined, m.get(o));\n";

#[test]
fn weak_collections_lower_for_the_js_host_without_the_c_library() {
    for target in ["wasm32-unknown-unknown", "wasm32-wasip1"] {
        let v = lower_for(WEAK, target).unwrap_or_else(|e| panic!("{target}: {e}"));
        if let Err(errs) = crate::verify(&v) {
            panic!("{target}: verify failed:\n{}", errs.join("\n"));
        }
    }
}
