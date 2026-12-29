//! Running WebAssembly builds (`velt run --target wasm32-…`):
//! - `wasm32-wasip1`: `$VELT_WASM_RUNNER <module> <args>`, else `wasmtime run --dir=. <module>
//!   <args>` (the current directory is the program's file-system view);
//! - `wasm32-unknown-unknown`: `node velt_web.mjs <module> <args>`, with the JS glue that every
//!   browser build writes next to its module ([`write_glue`]).

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// The JS glue for browser builds (see the file's header).
const GLUE: &str = include_str!("../../js/velt_web.mjs");
/// What a program of several threads has beside it (see the file's header).
const THREADS_GLUE: &str = include_str!("../../js/velt_threads.mjs");
/// File name of [`THREADS_GLUE`] next to a browser module of several threads.
const THREADS_GLUE_FILE: &str = "velt_threads.mjs";
/// File name of the glue next to a browser module.
pub const GLUE_FILE: &str = "velt_web.mjs";

/// Whether `target` is a WebAssembly target.
pub fn is_wasm(target: &str) -> bool {
    velt_codegen_llvm::is_wasm(target)
}

/// The error for a build for WASI on several threads, which no host runs: wasmtime dropped its
/// support for them (version 47). Without it the target would be an unknown one.
pub(super) fn refuse_wasi_threads(target: &str) -> Result<(), String> {
    let wasi = target.trim().strip_suffix("-threads").map(is_wasi);
    match wasi {
        Some(true) => Err(format!(
            "`{target}`: WASI has no threads (wasmtime removed `wasi-threads`); build for \
             wasm32-wasip1, where the program runs on one thread, or for a browser with \
             `--target wasm32-unknown-unknown-threads`"
        )),
        _ => Ok(()),
    }
}

fn is_wasi(target: &str) -> bool {
    is_wasm(target) && !is_browser(target)
}

pub(super) fn is_browser(target: &str) -> bool {
    matches!(
        target.trim(),
        "wasm32-unknown-unknown" | "wasm32-unknown-unknown-threads"
    )
}

/// After a browser build: write the glue next to the module (other targets: nothing).
pub fn write_glue(target: &str, module: &Path) -> Result<(), String> {
    if !is_browser(target) {
        return Ok(());
    }
    let write = |name: &str, text: &str| {
        let path = module.with_file_name(name);
        std::fs::write(&path, text).map_err(|e| format!("cannot write `{}`: {e}", path.display()))
    };
    if has_threads(target) {
        write(THREADS_GLUE_FILE, THREADS_GLUE)?;
    }
    write(GLUE_FILE, GLUE)
}

/// Whether `target` is a browser build for several threads
/// (docs/internals/design/wasm-threads.md).
fn has_threads(target: &str) -> bool {
    is_browser(target) && target.trim().ends_with("-threads")
}

/// The command that runs `module` with `args`.
pub fn runner(target: &str, module: &Path, args: &[OsString]) -> Result<Command, String> {
    if is_browser(target) {
        let mut cmd = Command::new("node");
        let glue = match has_threads(target) {
            true => THREADS_GLUE_FILE,
            false => GLUE_FILE,
        };
        cmd.arg(vpm::relpath::plain(&module.with_file_name(glue)))
            .arg(vpm::relpath::plain(module))
            .args(args);
        return Ok(cmd);
    }
    if let Some(runner) = std::env::var_os("VELT_WASM_RUNNER").filter(|r| !r.is_empty()) {
        let mut cmd = Command::new(runner);
        cmd.arg(module).args(args);
        return Ok(cmd);
    }
    let found = Command::new("wasmtime")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        return Err(
            "running wasm32-wasip1 programs needs wasmtime (https://wasmtime.dev: \
                    `brew install wasmtime`, or `curl https://wasmtime.dev/install.sh -sSf | \
                    bash`), or set $VELT_WASM_RUNNER"
                .into(),
        );
    }
    let mut cmd = Command::new("wasmtime");
    cmd.args(["run", "--dir=."]).arg(module).args(args);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glue_only_for_browser_builds() {
        let dir = tempfile::tempdir().unwrap();
        let module = dir.path().join("p.wasm");
        write_glue("wasm32-wasip1", &module).unwrap();
        assert!(!dir.path().join(GLUE_FILE).exists());
        write_glue("wasm32-unknown-unknown", &module).unwrap();
        let glue = std::fs::read_to_string(dir.path().join(GLUE_FILE)).unwrap();
        assert!(glue.contains("export async function runVelt"));
        assert!(!dir.path().join(THREADS_GLUE_FILE).exists());
        let threads = "wasm32-unknown-unknown-threads";
        write_glue(threads, &module).unwrap();
        assert!(dir.path().join(THREADS_GLUE_FILE).exists());
        let cmd = runner(threads, &module, &[]).unwrap();
        let glue = cmd.get_args().next().unwrap().to_string_lossy();
        assert!(glue.ends_with(THREADS_GLUE_FILE), "{glue}");
        let cmd = runner("wasm32-unknown-unknown", &module, &["x".into()]).unwrap();
        assert_eq!(cmd.get_program(), "node");
        assert_eq!(cmd.get_args().count(), 3);
    }

    #[test]
    fn wasi_on_threads_says_why_not() {
        for target in ["wasm32-wasip1-threads", "wasm32-wasi-threads"] {
            let e = refuse_wasi_threads(target).unwrap_err();
            assert!(e.contains("WASI has no threads"), "{e}");
        }
        for target in [
            "wasm32-wasip1",
            "wasm32-unknown-unknown-threads",
            "x-threads",
        ] {
            refuse_wasi_threads(target).unwrap();
        }
    }
}
