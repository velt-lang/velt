//! The environment and the working directory under a JS host, apart from wasm_goldens.rs (its
//! size). WASI's are std/process_env_cwd_portable's golden. And `process.memoryUsage()` on both
//! WebAssembly targets: the linear memory's size, which std reads with WebAssembly's
//! `memory.size` (velt_vir `wasm`).

use super::own_build_dir;
use super::wasm_tools::{build_runtime, missing_tools, root};

/// Under a JS host (std/process/env_js.velt, cwd_js.velt) the environment is the glue's table:
/// empty at the start, then what the program set, in the order first set, a change in place, a
/// removal taking the name out; a name with "=" or a NUL, or a value with a NUL, is not set, as
/// on the OSes. The working directory can't be read or changed: ENOTSUP, debug and `--release`.
#[test]
fn environment_and_working_directory_under_a_js_host() {
    let (target, runner) = ("wasm32-unknown-unknown", "node");
    if let Some(missing) = missing_tools(target, runner) {
        eprintln!("note: {missing} not available; skipping the environment on {target}");
        return;
    }
    let root = root();
    build_runtime(&root, target);
    let main = root.join("crates/veltc/tests/wasm_env/main.velt");
    let want = "0 unset\n\
        {\"B\":\"two\",\"A\":\"värde=1\",\"C\":\"\"} true unset\n\
        [ 'B', 'A', 'C' ] [ 'A', 'C', 'B' ] back\n\
        ENOTSUP: operation not supported on this platform\n\
        ENOTSUP: operation not supported on this platform\n";
    for mode in [None, Some("--release")] {
        let work = own_build_dir(&root, "golden-work-env-js", target);
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "--target", target])
            .args(mode)
            .arg(&main)
            .current_dir(&work)
            .output()
            .expect("run velt");
        let _ = std::fs::remove_dir_all(&work);
        let mode = mode.unwrap_or("debug");
        assert!(
            o.status.success(),
            "{mode}: exit {:?}\n{}",
            o.status,
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
            want,
            "{mode}"
        );
    }
}

/// Both figures are the linear memory's size in whole pages, equal, read again at each call, so
/// that an allocation of 32 MB shows in the second; debug and `--release`, under WASI and a JS
/// host.
#[test]
fn memory_usage_is_the_linear_memory() {
    let root = root();
    let main = root.join("crates/veltc/tests/wasm_memory/main.velt");
    let want = "true true true\ntrue true true 4000000\ntrue 16\n";
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping memoryUsage on {target}");
            continue;
        }
        build_runtime(&root, target);
        for mode in [None, Some("--release")] {
            let work = own_build_dir(&root, "golden-work-memory", target);
            let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["run", "--target", target])
                .args(mode)
                .arg(&main)
                .current_dir(&work)
                .output()
                .expect("run velt");
            let _ = std::fs::remove_dir_all(&work);
            let mode = mode.unwrap_or("debug");
            assert!(
                o.status.success(),
                "{target} {mode}: exit {:?}\n{}",
                o.status,
                String::from_utf8_lossy(&o.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
                want,
                "{target} {mode}"
            );
        }
    }
}
