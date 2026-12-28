//! How a program asks for threads in a browser: `build: { wasm: { threads: true } }` in its
//! package.velt, `--threads` for a single file, and what a build says where they can't be.
//!
//! Needs what the browser goldens need (tests/wasm_goldens.rs).

mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use std::path::{Path, PathBuf};
use std::process::Output;

const BROWSER: &str = "wasm32-unknown-unknown";
/// Prints how many workers it has, from the last of them.
const PROGRAM: &str = "import { currentWorker, workerCount } from \"velt/task\";

async function last(): Promise<i64> {
  return currentWorker() + 1;
}

async function main() {
  console.log(workerCount(), await spawn(last(), { worker: workerCount() - 1 }));
}
";

fn package(dir: &Path, name: &str, fields: &str) {
    std::fs::create_dir_all(dir.join("src")).expect("package dir");
    let text = format!(
        "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \
         \"{name}\", version: \"1.0.0\", {fields} }};\n"
    );
    std::fs::write(dir.join("package.velt"), text).expect("package.velt");
}

fn write(path: PathBuf, text: &str) {
    std::fs::write(path, text).expect("source file");
}

fn velt(dir: &Path, args: &[&str]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(dir)
        .args(args)
        .env("VELT_THREADS", "3")
        .output()
        .expect("run velt")
}

/// `velt run` in `dir` prints `want`.
fn prints(dir: &Path, args: &[&str], want: &str) {
    let o = velt(dir, args);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{args:?}: {err}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{args:?}: {err}");
}

/// The build in `dir` stops and says all of `says`.
fn refused(dir: &Path, args: &[&str], says: &[&str]) {
    let o = velt(dir, args);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "{args:?} is built");
    for s in says {
        assert!(err.contains(s), "{args:?} does not say `{s}`: {err}");
    }
}

/// A directory of this test's own; `None` without the tools.
fn work(name: &str) -> Option<PathBuf> {
    if let Some(missing) = wasm_tools::missing_tools(BROWSER, "node") {
        eprintln!("note: {missing} not available; skipping {name}");
        return None;
    }
    let root = wasm_tools::root();
    wasm_tools::build_runtime(&root, BROWSER);
    let dir =
        work_dir::work_dir(&root, "wasm-setting").join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("work dir");
    Some(dir)
}

#[test]
fn a_single_file_asks_with_the_flag() {
    let Some(dir) = work("flag") else { return };
    write(dir.join("a.velt"), PROGRAM);
    prints(
        &dir,
        &["run", "--target", BROWSER, "--threads", "a.velt"],
        "3 3\n",
    );
    prints(&dir, &["run", "--target", BROWSER, "a.velt"], "1 1\n");
    refused(
        &dir,
        &["build", "--threads", "a.velt"],
        &["`--threads`", "--target wasm32-unknown-unknown"],
    );
    refused(
        &dir,
        &["build", "--threads", "--target", "wasm32-wasip1", "a.velt"],
        &["`--threads`", "WASI"],
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_package_asks_in_its_package_velt() {
    let Some(dir) = work("package") else { return };
    package(&dir, "app", "build: { wasm: { threads: true } }");
    write(dir.join("src/main.velt"), PROGRAM);
    let run = ["run", "--target", BROWSER];
    prints(&dir, &run, "3 3\n");
    // A native build has its threads anyway.
    prints(&dir, &["run"], "3 3\n");
    // Nor does one for WASI use the setting: one package.velt serves several targets.
    if wasm_tools::missing_tools("wasm32-wasip1", "wasmtime").is_none() {
        wasm_tools::build_runtime(&wasm_tools::root(), "wasm32-wasip1");
        prints(&dir, &["run", "--target", "wasm32-wasip1"], "1 1\n");
    }

    package(&dir, "app", "build: { wasm: { threads: false } }");
    prints(&dir, &run, "1 1\n");
    // The flag is over the setting.
    prints(&dir, &["run", "--target", BROWSER, "--threads"], "3 3\n");
    package(&dir, "app", "build: { wasm: { threads: 4 } }");
    refused(
        &dir,
        &["build", "--target", BROWSER],
        &["package.velt", "`build.wasm.threads` must be a boolean"],
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_dependency_that_asks_for_threads_is_named_and_runs_without() {
    let Some(dir) = work("asks") else { return };
    let app = dir.join("app");
    package(
        &dir.join("pool"),
        "pool",
        "build: { wasm: { threads: true } }",
    );
    write(
        dir.join("pool/src/lib.velt"),
        "export function size(): i64 {\n  return 7;\n}\n",
    );
    package(&app, "app", "dependencies: { pool: { path: \"../pool\" } }");
    let program = PROGRAM.replace("await spawn", "size(), await spawn");
    write(
        app.join("src/main.velt"),
        &format!("import {{ size }} from \"pool\";\n{program}"),
    );
    let run = ["run", "--target", BROWSER];
    let notes = |args: &[&str], want: &str| {
        let o = velt(&app, args);
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{args:?}: {err}");
        err.matches("package `pool` asks for threads").count()
    };
    assert_eq!(notes(&run, "1 7 1\n"), 1);
    let with = ["run", "--target", BROWSER, "--threads"];
    assert_eq!(notes(&with, "3 7 3\n"), 0);
    assert_eq!(notes(&["run"], "3 7 3\n"), 0);
    let own = "dependencies: { pool: { path: \"../pool\" } }, build: { wasm: { threads: true } }";
    package(&app, "app", own);
    prints(&app, &run, "3 7 3\n");
    let _ = std::fs::remove_dir_all(dir);
}
