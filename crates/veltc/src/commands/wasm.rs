//! Running WebAssembly builds (`velt run --target wasm32-…`):
//! - `wasm32-wasip1`: `$VELT_WASM_RUNNER <module> <args>`, else `wasmtime run --dir=. <module>
//!   <args>` (the current directory is the program's file-system view);
//! - `wasm32-unknown-unknown`: `node velt_web.mjs <module> <args>`, with the JS glue that every
//!   browser build writes next to its module ([`write_glue`]).

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use super::project::Project;
use crate::cli::BuildArgs;

/// The JS glue for browser builds (see the file's header).
const GLUE: &str = include_str!("../../js/velt_web.mjs");
/// What a program of several threads has beside it (see the file's header).
const THREADS_GLUE: &str = include_str!("../../js/velt_threads.mjs");
/// File name of [`THREADS_GLUE`] next to a browser module of several threads.
const THREADS_GLUE_FILE: &str = "velt_threads.mjs";
/// The target of a browser build, and what its name ends with for several threads.
const BROWSER: &str = "wasm32-unknown-unknown";
const THREADS: &str = "-threads";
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
             `--target {BROWSER} --threads`"
        )),
        _ => Ok(()),
    }
}

/// The target of a browser build for several threads, when `args` or the root package ask for one:
/// `--threads`, else `build.wasm.threads` in its package.velt (`project`). `None`: the build keeps
/// its target. An error where `--threads` is given with a target that can't have them. Only the root
/// package's setting counts: a browser build without threads notes the dependencies that have it.
pub(super) fn thread_target(
    args: &BuildArgs,
    project: Option<&Project>,
) -> Result<Option<String>, String> {
    let setting = project.is_some_and(|p| p.manifest.wasm_threads());
    let target = args.target.as_deref();
    if asks_for_threads(args.threads, setting, target, args.host.is_some())? {
        return Ok(Some(format!("{BROWSER}{THREADS}")));
    }
    let one_thread =
        args.host.is_none() && target.is_some_and(|t| is_browser(t) && !has_threads(t));
    if let Some(p) = project.filter(|_| one_thread) {
        let mut names = vec![];
        for package in p.graph.packages().iter().filter(|dep| dep.root != p.root) {
            if vpm::Manifest::installed_at(&package.root)?.wasm_threads() {
                names.push(format!("`{}`", package.name));
            }
        }
        if !names.is_empty() {
            crate::style::note(&wish_for_threads(&names));
        }
    }
    Ok(None)
}

/// Whether a build for `target` (`host`: a `--host` package's) is one for several threads, with
/// `--threads` (`flag`) or `build.wasm.threads` (`setting`).
fn asks_for_threads(
    flag: bool,
    setting: bool,
    target: Option<&str>,
    host: bool,
) -> Result<bool, String> {
    let wasi = target.is_some_and(is_wasi);
    let browser = target.is_some_and(is_browser);
    let target = target.map(str::trim).unwrap_or_default();
    match flag {
        true if host => Err("`--threads` is for a browser; a `--host` build is for its host \
                                  package's platform, which runs a program on one thread"
            .into()),
        true if wasi => Err(format!(
            "`--threads`: WASI has no threads (`{target}`); build for a browser: `--target {BROWSER}`"
        )),
        true if !browser => Err(format!(
            "`--threads` is for a browser build, with `--target {BROWSER}`; a native program runs on \
             several threads without it"
        )),
        _ => Ok((flag || setting) && browser && !host),
    }
}

/// The note of a browser build on one thread whose dependencies `names` ask for several.
fn wish_for_threads(names: &[String]) -> String {
    let (packages, ask) = match names.len() {
        1 => ("package", "asks"),
        _ => ("packages", "ask"),
    };
    format!(
        "{packages} {} {ask} for threads, and this build has none: write `build: {{ wasm: {{ \
         threads: true }} }}` into your package.velt, or build with `--threads`",
        names.join(", ")
    )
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

    /// `--threads` and `build.wasm.threads`, against each kind of target.
    #[test]
    fn threads_are_for_a_browser() {
        let ask = |flag, setting, target| asks_for_threads(flag, setting, target, false);
        for browser in [BROWSER, "wasm32-unknown-unknown-threads"] {
            for (flag, setting) in [(true, false), (false, true), (true, true)] {
                assert_eq!(ask(flag, setting, Some(browser)), Ok(true));
            }
            assert_eq!(ask(false, false, Some(browser)), Ok(false));
        }
        let native = [
            None,
            Some("aarch64-apple-darwin"),
            Some("x86_64-unknown-linux-gnu"),
        ];
        for target in native {
            assert_eq!(ask(false, true, target), Ok(false), "not used natively");
            let e = ask(true, false, target).unwrap_err();
            assert!(e.contains("--target wasm32-unknown-unknown"), "{e}");
        }
        // One package.velt serves several targets: only the flag is an error.
        assert_eq!(ask(false, true, Some("wasm32-wasip1")), Ok(false));
        let e = ask(true, true, Some("wasm32-wasip1")).unwrap_err();
        assert!(e.starts_with("`--threads`") && e.contains("WASI"), "{e}");
        // A host package's platform has one thread.
        assert_eq!(asks_for_threads(false, true, None, true), Ok(false));
        let e = asks_for_threads(true, false, None, true).unwrap_err();
        assert!(e.contains("--host"), "{e}");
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
