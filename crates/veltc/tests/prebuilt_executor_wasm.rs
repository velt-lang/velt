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
/// promise, a module `let` and a module map written from the tasks. Each task sleeps on its timer,
/// then waits for the task before it (`after`) to count itself, so the order of the counts is the
/// program's, whatever order a busy machine fires the timers in.
const TASKS: &str = r#"let done = 0;
const byName = new Map<string, number>();

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => resolve(), ms);
  });
}

async function work(name: string, ms: number, after: Promise<number>): Promise<number> {
  await sleep(ms);
  await after;
  done += 1;
  byName.set(name, done);
  return ms * 2;
}

async function main() {
  const b = work("b", 10, Promise.resolve(0));
  const c = work("c", 40, b);
  const all = await Promise.all([work("a", 80, c), b, c]);
  console.log(all, done);
  const last = await work("d", 1, Promise.resolve(0));
  console.log(last, byName.get("b"), byName.get("c"), byName.get("a"), byName.get("d"));
  queueMicrotask(() => console.log("microtask"));
  await Promise.resolve();
  const p = work("e", 3, Promise.resolve(0));
  p.then((v) => console.log("then", v));
  console.log("await", await p);
  const s = await Promise.allSettled([Promise.resolve(1), Promise.reject(new Error("x"))]);
  console.log(s.map((r) => r.status).join(","));
  console.log("end");
}
"#;

const TASKS_OUT: &str =
    "[ 160, 20, 80 ] 3\n2 1 2 3 4\nmicrotask\nthen 6\nawait 6\nfulfilled,rejected\nend\n";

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

/// A captured variable written from a function value, then a timer: a debug build checks the
/// cell's owner in the executor's table (sched_cells.velt).
const CELLS: &str = r#"async function main() {
  let last = "";
  const f = (v: string) => {
    last = v;
  };
  const fs = [f];
  fs[0]("a");
  await new Promise<void>((r) => setTimeout(() => r(), 0));
  console.log(last);
}
"#;

/// A task's uncaught error after lines printed in turns before it: the executor's exit, in the
/// object, flushes stdout (the program's buffer, std's writer under WASI) before the report.
const UNCAUGHT: &str = r#"async function fail(): Promise<void> {
  await Promise.resolve();
  console.log("before");
  throw new Error("boom");
}

async function main() {
  console.log("start");
  await fail();
}
"#;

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
    let built = build(dir, file, src, args, env);
    let ran = run(dir, file);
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

/// The build of [`velt`], which must succeed: its stderr is the build's.
fn build(dir: &Path, file: &str, src: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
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
    built
}

/// The module [`build`] made of `file`, run under wasmtime with a deadline, its stdout and stderr
/// pipes.
fn run(dir: &Path, file: &str) -> Output {
    let wasm = Path::new("target/velt").join(Path::new(file).with_extension("wasm"));
    no_window::command("wasmtime")
        .args(["run", "-W", "timeout=120s", "--dir=."])
        .arg(&wasm)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Whether the build linked the executor's object: the stats name the module of the first hook
/// looked up (any of the executor's modules), then how many objects were linked.
fn linked(o: &Output) -> bool {
    let err = text(&o.stderr);
    // The executor's object, named by whichever of its modules the build reached first: other
    // modules' objects (std's number printers') are linked too.
    let found = err.lines().any(|l| {
        let module = l.strip_prefix("velt: prebuilt hooks: std/lang/hooks/");
        let module = module.and_then(|m| m.strip_suffix(": object found"));
        module.is_some_and(|m| {
            ["sched", "program_thread", "module_blocks"]
                .iter()
                .any(|e| m.starts_with(e))
        })
    });
    found && err.contains("objects linked")
}

/// The build `served` linked the executor's object, which the build `filled` was to store: else
/// what both said (why the lookup took no object, or why the fill stored none).
#[track_caller]
fn assert_linked(served: &Output, filled: &Output, what: &str) {
    assert!(
        linked(served),
        "{what}: no executor object linked\n{}\n--- the build that was to store it:\n{}",
        text(&served.stderr),
        text(&filled.stderr)
    );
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
        assert_linked(&served, &filled, &format!("{mode:?}"));
        // The executor is some 20,000 lines of std, and the program loads none of them.
        assert!(
            std_lines(&served) + 15_000 < std_lines(&off),
            "{mode:?}: {} std lines with the object, {} without",
            std_lines(&served),
            std_lines(&off)
        );
    }
}

const JS_HOST: &str = "wasm32-unknown-unknown";

/// `velt run --target wasm32-unknown-unknown -v <args> a.velt` in `dir` (the module run by the
/// JS glue under node), `src` written to `a.velt`, with the same std, build cache and stats as
/// [`velt`]. Its stdout is the program's, its stderr the build's.
fn js_host(dir: &Path, src: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    std::fs::write(dir.join("a.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "--target", JS_HOST, "-v"])
        .args(args)
        .arg("a.velt")
        .current_dir(dir)
        .env("VELT_STD", repo().join("std"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let o = cmd.output().unwrap();
    assert!(o.status.success(), "{}", text(&o.stderr));
    o
}

/// Under a JS host too the program calls the executor's object once the cache holds it, and loads
/// none of the executor; the module still exports the entry points the glue calls between turns
/// (`velt_turn`, `velt_settle`), which the object defines. Same output as without it, in debug
/// and release builds.
#[test]
fn a_js_host_program_calls_the_executor_s_object() {
    if let Some(missing) = wasm_tools::missing_tools(JS_HOST, "node") {
        eprintln!("note: {missing} not available; skipping the executor's object on {JS_HOST}");
        return;
    }
    wasm_tools::build_runtime(&repo(), JS_HOST);
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let off = js_host(dir, TASKS, &[], &[OFF]);
    assert_eq!(text(&off.stdout), TASKS_OUT);
    let filled = js_host(dir, TASKS, &[], &[FILL]);
    assert_eq!(text(&filled.stdout), TASKS_OUT);
    assert!(!linked(&filled), "{}", text(&filled.stderr));
    for mode in [&[][..], &["--release"]] {
        let served = js_host(dir, TASKS, mode, &[]);
        assert_eq!(text(&served.stdout), TASKS_OUT, "{mode:?}");
        assert_linked(&served, &filled, &format!("{mode:?}"));
        assert!(
            std_lines(&served) + 15_000 < std_lines(&off),
            "{mode:?}: {} std lines with the object, {} without",
            std_lines(&served),
            std_lines(&off)
        );
        let exports = exports(&std::fs::read(dir.join("target/velt/a.wasm")).unwrap());
        // A release module exports what its own imports need: no host's promise settles in this one.
        let settles = match mode {
            [] => &["velt_turn", "velt_settle"][..],
            _ => &["velt_turn"],
        };
        for name in settles {
            assert!(
                exports.iter().any(|e| e == *name),
                "{mode:?}: no {name} export in {exports:?}"
            );
        }
    }
}

/// Programs with something of the executor's the plain object is without, each alone: a Node timer, a
/// yield, a promise awaited by another task than the one that made it, and its rejection.
const NEED_MORE: [(&str, &str, &str); 4] = [
    (
        "a timer",
        "await new Promise<void>((done) => { setTimeout(() => done(), 1); });\nconsole.log(\"on\");\n",
        "on\n",
    ),
    (
        "a yield",
        "async function f(n: number) { for (let i = 0; i < 2; i++) { console.log(n, i); await yieldNow(); } }\nawait Promise.all([f(1), f(2)]);\n",
        "1 0\n2 0\n1 1\n2 1\n",
    ),
    (
        "a promise handed over",
        "async function make(): Promise<number> { await sleep(1); return 7; }\nasync function take(p: Promise<number>): Promise<number> { return (await p) + 1; }\nconsole.log(await spawn(take(make())));\n",
        "8\n",
    ),
    (
        "a rejection handed over",
        "async function make(): Promise<number> { await sleep(1); throw new Error(\"no\"); }\nasync function take(p: Promise<number>): Promise<string> { try { return `${await p}`; } catch (e) { return \"caught\"; } }\nconsole.log(await spawn(take(make())));\n",
        "caught\n",
    ),
];

/// A program without any of them.
const AWAITS: &str = "async function f(n: number): Promise<number> { await sleep(1); return n * 2; }\nconst r = await Promise.all([f(1), f(2)]);\nconsole.log(r.join());\n";

/// A program links the executor's plain object, with which a module for a browser is smaller,
/// unless it does something the plain one is without: then the full one. The output is that of a build
/// that links none.
#[test]
fn a_program_links_the_full_executor_only_where_it_needs_it() {
    if let Some(missing) = wasm_tools::missing_tools(JS_HOST, "node") {
        eprintln!("note: {missing} not available; skipping the executor's two objects");
        return;
    }
    wasm_tools::build_runtime(&repo(), JS_HOST);
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let filled = js_host(dir, AWAITS, &[], &[FILL]);
    let served = js_host(dir, AWAITS, &["--release"], &[]);
    assert_linked(&served, &filled, "awaits");
    assert_eq!(text(&served.stdout), "2,4\n");
    let plain = "velt: prebuilt hooks: plain executor";
    assert!(
        text(&served.stderr).contains(plain),
        "{}",
        text(&served.stderr)
    );
    let small = std::fs::metadata(dir.join("target/velt/a.wasm"))
        .unwrap()
        .len();
    for (what, src, out) in NEED_MORE {
        for mode in [&[][..], &["--release"]] {
            let off = js_host(dir, src, mode, &[OFF]);
            assert_eq!(text(&off.stdout), out, "{what} {mode:?} without objects");
            let served = js_host(dir, src, mode, &[]);
            assert_eq!(text(&served.stdout), out, "{what} {mode:?}");
            let said = text(&served.stderr);
            let full = "velt: prebuilt hooks: full executor";
            assert!(said.contains(full), "{what} {mode:?}: {said}");
        }
        let full = std::fs::metadata(dir.join("target/velt/a.wasm"))
            .unwrap()
            .len();
        assert!(
            small + 8_000 < full,
            "{what}: {small} bytes plain, {full} full"
        );
    }
}

/// An unsigned LEB128 number at `at`, which moves past it.
fn leb(wasm: &[u8], at: &mut usize) -> usize {
    let (mut n, mut shift) = (0, 0);
    loop {
        let b = wasm[*at];
        *at += 1;
        n |= ((b & 0x7f) as usize) << shift;
        if b & 0x80 == 0 {
            return n;
        }
        shift += 7;
    }
}

/// The names in a module's export section (section 7), not its name section's.
fn exports(wasm: &[u8]) -> Vec<String> {
    let mut at = 8;
    while at < wasm.len() {
        let id = wasm[at];
        at += 1;
        let size = leb(wasm, &mut at);
        if id != 7 {
            at += size;
            continue;
        }
        let mut names = vec![];
        for _ in 0..leb(wasm, &mut at) {
            let len = leb(wasm, &mut at);
            names.push(text(&wasm[at..at + len]));
            at += len + 1;
            leb(wasm, &mut at);
        }
        return names;
    }
    vec![]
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
    let filled = velt(dir, "a.velt", TASKS, &[], &[FILL]);
    assert_linked(&velt(dir, "a.velt", TASKS, &[], &[]), &filled, "tasks");
    let signal = velt(dir, "s.velt", SIGNAL, &[], &[]);
    assert_eq!(text(&signal.stdout), SIGNAL_OUT);
    assert!(!linked(&signal), "{}", text(&signal.stderr));
}

/// A program that installs a value on the workers (velt/task, #5224).
const INSTALL: &str = r#"import { installOnWorkers } from "velt/task";

async function main() {
  const inst = installOnWorkers((k: number): number => k + 1);
  const r = await inst.spawnOn(0, async (f: (k: number) => number): Promise<number> => f(1));
  console.log(`worker answered ${r}`);
}

await main();
"#;

/// A program that installs on the workers loads the isolates' modules, private to the executor's
/// object (velt_common `prebuilt.rs`), so it compiles the executor with them in place of the
/// object, whose isolate hooks are those of a program without isolates; and its snapshot of
/// module state runs on wasm32, where the copy glue's call by address once trapped.
#[test]
fn a_program_that_installs_on_the_workers_links_no_executor_object() {
    if !ready() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    velt(dir, "a.velt", TASKS, &[], &[FILL]);
    assert!(linked(&velt(dir, "a.velt", TASKS, &[], &[])));
    let install = velt(dir, "i.velt", INSTALL, &[], &[]);
    assert_eq!(
        text(&install.stdout),
        "worker answered 2\n",
        "{}",
        text(&install.stderr)
    );
    assert!(!linked(&install), "{}", text(&install.stderr));
}

/// A debug build that links the object checks cells in the executor's table, as one that
/// compiles the executor does: through the object's hooks, never the runtime's `velt_rt_cell_*`,
/// which key a cell's owner by the runtime's task (0 for every task of this executor).
#[test]
fn a_debug_build_with_the_object_checks_cells_in_the_executor_s_table() {
    if !ready() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let filled = velt(dir, "c.velt", CELLS, &[], &[FILL]);
    let served = velt(dir, "c.velt", CELLS, &[], &[]);
    assert_eq!(text(&served.stdout), "a\n");
    assert_linked(&served, &filled, "served");
    let wasm = std::fs::read(dir.join("target/velt/c.wasm")).unwrap();
    let names = |what: &[u8]| wasm.windows(what.len()).any(|w| w == what);
    assert!(
        !names(b"velt_rt_cell_"),
        "the runtime's cell check is linked"
    );
    assert!(
        names(b"velt_hook_sched_cell_"),
        "no cell hook of the executor's object"
    );
}

/// Under WASI the executor's object calls the program's writer (std's, whose buffer is the
/// program's): what the program printed goes out before an uncaught error's report, which ends
/// the run with a failure, in debug and release builds.
#[test]
fn the_executor_s_object_writes_through_the_program_s_writer() {
    if !ready() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let filled = build(dir, "u.velt", UNCAUGHT, &[], &[FILL]);
    for mode in [&[][..], &["--release"]] {
        let served = build(dir, "u.velt", UNCAUGHT, mode, &[]);
        assert_linked(&served, &filled, &format!("{mode:?}"));
        let ran = run(dir, "u.velt");
        assert!(!ran.status.success(), "{mode:?}");
        assert_eq!(text(&ran.stdout), "start\nbefore\n", "{mode:?}");
        let err = text(&ran.stderr);
        assert!(err.contains("boom"), "{mode:?}: {err}");
    }
}

/// `from`'s files below `to`.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// A toolchain that ships the executor's object for wasm32-wasip1 (`velt cache hooks --target
/// wasm32-wasip1` into `lib/hooks/wasm32-wasip1`): an async program links it with the build
/// cache off, though its manifest lists thread-local values (WebAssembly's are the program's
/// globals, which the object shares).
#[test]
fn a_toolchain_s_executor_object_is_linked() {
    if !ready() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let prefix = tmp.path().join("prefix");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_velt"));
    std::fs::create_dir_all(prefix.join("bin")).unwrap();
    std::fs::copy(&exe, prefix.join("bin").join(exe.file_name().unwrap())).unwrap();
    copy_tree(&repo().join("std"), &prefix.join("std"));
    let runtime =
        (exe.parent().unwrap().parent().unwrap()).join(format!("{TARGET}/debug/libvelt_support.a"));
    let lib = prefix.join("lib").join(TARGET);
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::copy(&runtime, lib.join("libvelt_support.a")).unwrap();
    let velt = |args: &[&str]| {
        let o = no_window::command(prefix.join("bin").join(exe.file_name().unwrap()))
            .args(args)
            .current_dir(tmp.path())
            .env_remove("VELT_STD")
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_STD_OBJECT_STATS", "1")
            .env("VELT_BUILD_STAMP", "off")
            .env_remove("VELT_STD_OBJECT_FILL")
            .env_remove("VELT_PREBUILT_HOOKS")
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", text(&o.stderr));
        o
    };
    let hooks = prefix.join("lib").join("hooks");
    velt(&[
        "cache",
        "hooks",
        "--out",
        hooks.to_str().unwrap(),
        "--target",
        TARGET,
    ]);
    let manifest = std::fs::read_to_string(hooks.join(TARGET).join("lang_hooks_sched.manifest"));
    assert!(manifest.unwrap().lines().any(|l| l.starts_with("tls ")));
    std::fs::write(tmp.path().join("a.velt"), TASKS).unwrap();
    let built = velt(&["build", "--target", TARGET, "-v", "a.velt"]);
    let err = text(&built.stderr);
    assert!(err.contains(": object found (shipped)"), "{err}");
    let ran = no_window::command("wasmtime")
        .args(["run", "-W", "timeout=120s", "--dir=.", "target/velt/a.wasm"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(text(&ran.stdout), TASKS_OUT, "{}", text(&ran.stderr));
}
