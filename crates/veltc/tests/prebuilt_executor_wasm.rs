//! The executor in Velt as one prebuilt object on WebAssembly (velt_common
//! `std_hooks/prebuilt.rs` `EXECUTOR`): where the build cache holds it, an async wasm32-wasip1
//! program calls its entry points and loads none of the executor (nor module_blocks.velt, which
//! the object serves too); where it doesn't, the program loads the executor as before. Same
//! output either way, in debug and release builds. A program that also loads a std module holding
//! executor internals (`AbortSignal`'s, std/task/signal_core.velt) links no object of it: the
//! object's state would be in two copies.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

/// Tasks, timers and module state: async functions awaited together and in turn, a timer's
/// promise, a module `let` and a module map written from the tasks.
const TASKS: &str = r#"let done = 0;
const byName = new Map<string, number>();

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => resolve(), ms);
  });
}

async function work(name: string, ms: number): Promise<number> {
  await sleep(ms);
  done += 1;
  byName.set(name, done);
  return ms * 2;
}

async function main() {
  const all = await Promise.all([work("a", 20), work("b", 5), work("c", 10)]);
  console.log(all, done);
  const last = await work("d", 1);
  console.log(last, byName.get("b"), byName.get("c"), byName.get("a"), byName.get("d"));
  queueMicrotask(() => console.log("microtask"));
  await Promise.resolve();
  const p = work("e", 3);
  p.then((v) => console.log("then", v));
  console.log("await", await p);
  const s = await Promise.allSettled([Promise.resolve(1), Promise.reject(new Error("x"))]);
  console.log(s.map((r) => r.status).join(","));
  console.log("end");
}
"#;

const TASKS_OUT: &str =
    "[ 40, 10, 20 ] 3\n2 1 2 3 4\nmicrotask\nthen 6\nawait 6\nfulfilled,rejected\nend\n";

/// The same with an `AbortSignal`, whose module imports the executor's internals.
const SIGNAL: &str = r#"function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => resolve(), ms);
  });
}

async function main() {
  const c = new AbortController();
  console.log(c.signal.aborted);
  await sleep(5);
  c.abort();
  console.log(c.signal.aborted);
}
"#;

const SIGNAL_OUT: &str = "false\ntrue\n";

const TARGET: &str = "wasm32-wasip1";

/// Skipped (with a note) without wasm32-wasip1's tools; the runtime built for it otherwise.
fn ready() -> bool {
    if let Some(missing) = wasm_tools::missing_tools(TARGET, "wasmtime") {
        eprintln!("note: {missing} not available; skipping the executor's object on {TARGET}");
        return false;
    }
    wasm_tools::build_runtime(&repo(), TARGET);
    true
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `velt build --target wasm32-wasip1 <args> <file>` in `dir`, whose `src` is written to `file`,
/// with the repository's std, the build cache `dir/cache` and the stats of the std cache (`env`
/// adds variables), then the program run under wasmtime with a deadline (a program waiting
/// forever, as on an executor that never fires its timers, fails rather than hangs the test).
/// Its stdout is the program's, its stderr the build's.
fn velt(dir: &Path, file: &str, src: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    std::fs::write(dir.join(file), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--target", TARGET, "-v"])
        .args(args)
        .arg(file)
        .current_dir(dir)
        .env("VELT_STD", repo().join("std"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        // A build the stamp finds up to date checks nothing: every build here compiles.
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let built = cmd.output().unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));
    let wasm = Path::new("target/velt").join(Path::new(file).with_extension("wasm"));
    let ran = no_window::command("wasmtime")
        .args(["run", "-W", "timeout=120s", "--dir=."])
        .arg(&wasm)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        ran.status.success(),
        "{}\n{}",
        text(&ran.stderr),
        text(&built.stderr)
    );
    Output {
        stdout: ran.stdout,
        ..built
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Whether the build linked the executor's object: the stats name the module of the first hook
/// looked up (any of the executor's modules), then how many objects were linked.
fn linked(o: &Output) -> bool {
    let err = text(&o.stderr);
    let found = err.lines().any(|l| {
        l.starts_with("velt: prebuilt hooks: std/lang/hooks/") && l.ends_with(": object found")
    });
    found && err.contains("objects linked")
}

/// The std lines a `-v` build says it loaded.
fn std_lines(o: &Output) -> usize {
    let err = text(&o.stderr);
    let line = (err.lines())
        .find(|l| l.ends_with("std lines loaded"))
        .unwrap_or_else(|| panic!("no std line count in\n{err}"));
    let n = line.trim_start_matches("velt:").trim().split(' ').next();
    n.and_then(|n| n.parse().ok()).unwrap()
}

const FILL: (&str, &str) = ("VELT_PREBUILT_HOOKS", "fill");
const OFF: (&str, &str) = ("VELT_PREBUILT_HOOKS", "0");

/// Without the object the executor is loaded (and, filling, the object stored); with it the
/// program calls the object and loads none of the executor. Same output in debug and release
/// builds, which link the same object.
#[test]
fn an_async_wasm_program_calls_the_executor_s_object() {
    if !ready() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let off = velt(dir, "a.velt", TASKS, &[], &[OFF]);
    assert_eq!(text(&off.stdout), TASKS_OUT);
    let filled = velt(dir, "a.velt", TASKS, &[], &[FILL]);
    assert_eq!(text(&filled.stdout), TASKS_OUT);
    assert!(!linked(&filled), "{}", text(&filled.stderr));
    for mode in [&[][..], &["--release"]] {
        let served = velt(dir, "a.velt", TASKS, mode, &[]);
        assert_eq!(text(&served.stdout), TASKS_OUT, "{mode:?}");
        assert!(linked(&served), "{mode:?}\n{}", text(&served.stderr));
        // The executor is some 20,000 lines of std, and the program loads none of them.
        assert!(
            std_lines(&served) + 15_000 < std_lines(&off),
            "{mode:?}: {} std lines with the object, {} without",
            std_lines(&served),
            std_lines(&off)
        );
    }
}

/// A program that loads `AbortSignal`'s module, which imports the executor's internals, loads
/// the executor with them and links no object of it, with the object in the cache.
#[test]
fn a_program_with_executor_internals_links_no_executor_object() {
    if !ready() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    velt(dir, "a.velt", TASKS, &[], &[FILL]);
    assert!(linked(&velt(dir, "a.velt", TASKS, &[], &[])));
    let signal = velt(dir, "s.velt", SIGNAL, &[], &[]);
    assert_eq!(text(&signal.stdout), SIGNAL_OUT);
    assert!(!linked(&signal), "{}", text(&signal.stderr));
}
