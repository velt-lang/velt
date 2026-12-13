//! An async program's WebAssembly module, under WASI and on a JS host, links no Rust of the runtime
//! library's: its start calls the program's `velt_main` itself, its blocks are wasi-libc's
//! `malloc`'s (#2196), and its tasks run on std's executor (#3905). Read in the `--release` module's
//! name section. Each part is skipped with a note when its tools are missing.

mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use wasm_tools::{build_runtime, missing_tools, root};

#[test]
fn wasm_modules_link_no_runtime_rust() {
    let root = root();
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping the check on {target}");
            continue;
        }
        build_runtime(&root, target);
        // A directory of this process's own: a build leaves its object next to the program.
        let work = work_dir::work_dir(&root, "golden-work-no-rt-exec")
            .join(format!("{target}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).expect("work dir");
        // Without prebuilt hook objects, and linking those its first build stores.
        let cache = work.join("cache");
        let build = |name: &str, hooks: &str| {
            let module = work.join(name);
            let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["build", "--release", "--target", target])
                .arg(root.join("tests/golden/m3/async_basic.velt"))
                .arg("-o")
                .arg(&module)
                .env("VELT_BUILD_CACHE", &cache)
                .env("VELT_PREBUILT_HOOKS", hooks)
                .current_dir(&work)
                .output()
                .expect("run velt");
            assert!(
                o.status.success(),
                "{target}: velt build: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            std::fs::read(&module).expect("the module")
        };
        let plain = build("plain.wasm", "0");
        build("storing.wasm", "fill");
        let prebuilt = build("prebuilt.wasm", "fill");
        assert!(plain != prebuilt, "{target}: no prebuilt object linked");
        for bytes in [plain, prebuilt] {
            check_module(target, &bytes);
        }
        let _ = std::fs::remove_dir_all(&work);
    }
}

/// What the module of [`wasm_modules_link_no_runtime_rust`] for `target` may not hold.
fn check_module(target: &str, bytes: &[u8]) {
    let has = |s: &[u8]| bytes.windows(s.len()).any(|w| w == s);
    if !has(b"velt_main") {
        eprintln!("note: {target}'s module has no name section; skipping the check");
        return;
    }
    for rust in ["velt_rt_wasm", "std::panicking", "core::panicking"] {
        assert!(
            !has(rust.as_bytes()),
            "{target}: the module links the runtime library's Rust ({rust})"
        );
    }
    // wasi-libc's allocator, which a JS host's module links too, imports nothing of WASI's.
    if target == "wasm32-unknown-unknown" {
        assert!(
            !has(b"wasi_snapshot_preview1"),
            "a JS host's module imports WASI"
        );
    }
}
