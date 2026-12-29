//! An async program's WebAssembly module, under WASI and on a JS host, links no Rust of the runtime
//! library's: its start calls the program's `velt_main` itself, its blocks are wasi-libc's
//! `malloc`'s (#2196), and its tasks run on std's executor (#3905). Read in the `--release` module's
//! name section. Without its tools: tests/missing_tool.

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

/// A program that runs over its stack stops at the memory's start: nothing lies below the stack, on
/// every WebAssembly target and with whatever linker is found.
#[test]
fn the_first_stack_lies_below_the_data() {
    let root = root();
    for (target, runtime, runner) in [
        ("wasm32-wasip1", "wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "wasm32-unknown-unknown", "node"),
        (
            "wasm32-unknown-unknown-threads",
            "wasm32-unknown-unknown",
            "node",
        ),
    ] {
        if let Some(missing) = missing_tools(runtime, runner) {
            eprintln!("note: {missing} not available; skipping the check on {target}");
            continue;
        }
        build_runtime(&root, runtime);
        let work = work_dir::work_dir(&root, "golden-work-stack")
            .join(format!("{target}-{}", std::process::id()));
        std::fs::create_dir_all(&work).expect("work dir");
        let module = work.join("m.wasm");
        let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--target", target])
            .arg(root.join("tests/golden/m3/async_basic.velt"))
            .arg("-o")
            .arg(&module)
            .current_dir(&work)
            .output()
            .expect("run velt");
        let said = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{target}: velt build: {said}");
        let (stack, data) = layout(&std::fs::read(&module).expect("the module"));
        assert_eq!(stack, 8 << 20, "{target}: the stack pointer's start");
        assert!(!data.is_empty(), "{target}: no address of data found");
        assert!(
            data.iter().all(|&at| at >= stack),
            "{target}: {stack} {data:?}"
        );
        let _ = std::fs::remove_dir_all(&work);
    }
}

/// Where a module's stack pointer starts (its first global) and the addresses of its data: its
/// segments', and those its other globals hold (a module of several threads places its segments
/// itself, and exports two addresses).
fn layout(bytes: &[u8]) -> (i64, Vec<i64>) {
    let mut at = 8;
    let (mut globals, mut data) = (vec![], vec![]);
    while at < bytes.len() {
        let section = bytes[at];
        at += 1;
        let size = leb(bytes, &mut at) as usize;
        let end = at + size;
        if section == 6 {
            for _ in 0..leb(bytes, &mut at) {
                at += 2;
                globals.extend(constant(bytes, &mut at));
            }
        } else if section == 11 {
            for _ in 0..leb(bytes, &mut at) {
                let kind = leb(bytes, &mut at);
                if kind == 2 {
                    leb(bytes, &mut at);
                }
                if kind != 1 {
                    data.extend(constant(bytes, &mut at));
                }
                at += leb(bytes, &mut at) as usize;
            }
        }
        at = end;
    }
    let others = globals.iter().skip(1).copied().filter(|&v| v != 0);
    data.extend(others);
    (globals[0], data)
}

/// The `i32.const` of a constant expression at `at`, which moves past its end.
fn constant(bytes: &[u8], at: &mut usize) -> Option<i64> {
    let value = (bytes[*at] == 0x41).then(|| {
        *at += 1;
        let from = *at;
        let v = leb(bytes, at) as i64;
        let bits = 7 * (*at - from) as u32;
        // Signed: the last byte's sixth bit is the sign.
        (v << (64 - bits)) >> (64 - bits)
    });
    while bytes[*at] != 0x0b {
        *at += 1;
    }
    *at += 1;
    value
}

fn leb(bytes: &[u8], at: &mut usize) -> u64 {
    let (mut value, mut shift) = (0, 0);
    loop {
        let b = bytes[*at];
        *at += 1;
        value |= u64::from(b & 127) << shift;
        shift += 7;
        if b & 128 == 0 {
            return value;
        }
    }
}

/// What the module of [`wasm_modules_link_no_runtime_rust`] for `target` may not hold.
fn check_module(target: &str, bytes: &[u8]) {
    let has = |s: &[u8]| bytes.windows(s.len()).any(|w| w == s);
    if !has(b"velt_main") {
        eprintln!("note: {target}'s module has no name section; skipping the check");
        return;
    }
    for rust in ["std::panicking", "core::panicking"] {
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
