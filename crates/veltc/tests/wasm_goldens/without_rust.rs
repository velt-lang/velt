//! An installed toolchain builds for both WebAssembly targets without Rust: the browser's runtime
//! comes with the toolchain, with wasi-libc's `libc.a` for its allocator
//! (`lib/wasm32-unknown-unknown/`), WASI's with wasi-libc in its target
//! pack (`lib/targets/wasm32-wasip1/`, what `velt target add wasm32-wasip1` installs). Apart from
//! wasm_goldens.rs (its size).

use std::path::{Path, PathBuf};

use super::own_build_dir;
use super::wasm_tools::{build_runtime, missing_tools, root};
use velt_link::wasm::{runtime_lib_candidates, WasmFlavor, WASI_LIBC_FILES};

/// The runtime library cargo built for `flavor` beside the `velt` under test.
fn built_runtime(velt: &Path, flavor: WasmFlavor) -> PathBuf {
    runtime_lib_candidates(velt.parent().expect("velt's directory"), flavor)
        .into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("no {} runtime built", flavor.rust_triple()))
}

/// The output of a command, with what it printed if it failed.
fn ok(o: std::process::Output, what: &str) -> String {
    assert!(
        o.status.success(),
        "{what}: exit {:?}\n{}{}",
        o.status,
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

/// A prefix laid out like an installed toolchain with the WASI pack, whose `velt` runs with no
/// Rust on `PATH` and an empty rustup home: hello builds and runs on both targets, debug and
/// `--release`. Without the pack's wasi-libc the build fails naming the command that installs it.
#[test]
#[cfg(unix)]
fn an_installed_toolchain_builds_webassembly_without_rust() {
    let wasi = "wasm32-wasip1";
    let browser = "wasm32-unknown-unknown";
    for (target, runner) in [(wasi, "wasmtime"), (browser, "node")] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping WebAssembly without Rust");
            return;
        }
    }
    let root = root();
    build_runtime(&root, wasi);
    build_runtime(&root, browser);
    let velt = PathBuf::from(env!("CARGO_BIN_EXE_velt"));
    // What the toolchain gets from Rust here, looked up while Rust is still on PATH: rustup's
    // wasi-libc (the pack's source, scripts/package.sh) and rust-lld (standing in for the bundled
    // lld, which a checkout does not build).
    let libc = velt_link::wasm::wasi_libc_dir(Path::new(""), WasmFlavor::Wasi)
        .expect("rustup's wasi-libc");
    let lld = velt_link::bundled::find_lld().expect("rust-lld");

    let work = own_build_dir(&root, "golden-work-without-rust", wasi);
    let prefix = work.join("velt");
    let pack = prefix.join("lib/targets").join(wasi);
    for d in [
        prefix.join("bin"),
        prefix.join("lib/velt"),
        prefix.join("lib").join(browser),
        pack.clone(),
    ] {
        std::fs::create_dir_all(d).expect("prefix");
    }
    let copy = |from: &Path, to: PathBuf| {
        std::fs::copy(from, &to).unwrap_or_else(|e| panic!("copy {}: {e}", from.display()));
    };
    copy(&velt, prefix.join("bin/velt"));
    // A link, so rust-lld still finds its libraries beside where it really is.
    std::os::unix::fs::symlink(&lld, prefix.join("lib/velt/lld")).expect("link lld");
    let rt = velt_link::wasm::RUNTIME_LIB_NAME;
    copy(
        &built_runtime(&velt, WasmFlavor::Browser),
        prefix.join("lib").join(browser).join(rt),
    );
    copy(
        &libc.join("libc.a"),
        prefix.join("lib").join(browser).join("libc.a"),
    );
    copy(&built_runtime(&velt, WasmFlavor::Wasi), pack.join(rt));
    for f in WASI_LIBC_FILES {
        copy(&libc.join(f), pack.join(f));
    }
    std::fs::write(work.join("hello.velt"), "console.log(\"Hello, Velt!\");\n").expect("hello");

    // rustup's homes empty, so its `rustc` and `cargo` on PATH run nothing.
    let empty = work.join("empty");
    std::fs::create_dir_all(&empty).expect("empty");
    let no_rust = |cmd: &mut std::process::Command| {
        cmd.env("RUSTUP_HOME", &empty)
            .env("CARGO_HOME", &empty)
            .env_remove("RUSTUP_TOOLCHAIN")
            .env_remove("RUSTC");
    };
    let mut rustc = crate::no_window::command("rustc");
    no_rust(rustc.arg("--version"));
    if rustc.output().is_ok_and(|o| o.status.success()) {
        eprintln!("note: rustc runs without rustup here; skipping WebAssembly without Rust");
        let _ = std::fs::remove_dir_all(&work);
        return;
    }
    let velt_in = |args: &[&str]| {
        let mut cmd = crate::no_window::command(prefix.join("bin/velt"));
        no_rust(&mut cmd);
        cmd.args(args)
            .current_dir(&work)
            .env("VELT_STD", root.join("std"))
            .env_remove("VELT_SUPPORT_LIB")
            .env_remove("VELT_WASI_SYSROOT")
            .env_remove("VELT_LINKER")
            .output()
            .expect("run velt")
    };

    for target in [wasi, browser] {
        for mode in [&[][..], &["--release"][..]] {
            let mut args = vec!["run", "--target", target];
            args.extend(mode);
            args.push("hello.velt");
            let out = ok(velt_in(&args), &format!("velt {args:?}"));
            assert_eq!(out, "Hello, Velt!\n", "{target} {mode:?}");
        }
    }

    std::fs::remove_file(pack.join("libc.a")).expect("remove libc.a");
    let o = velt_in(&["build", "--target", wasi, "hello.velt", "-o", "hello.wasm"]);
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "built without wasi-libc");
    assert!(stderr.contains("velt target add wasm32-wasip1"), "{stderr}");
    let _ = std::fs::remove_dir_all(&work);
}
