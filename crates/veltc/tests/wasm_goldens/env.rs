//! The environment and the working directory under a JS host, apart from wasm_goldens.rs (its
//! size). WASI's are std/process_env_cwd_portable's golden.

use super::own_build_dir;
use super::wasm_tools::{build_runtime, missing_tools, root};

/// Under a JS host (std/process/env_js.velt, cwd_js.velt) the environment is std's own table:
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
