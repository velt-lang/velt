//! A C library's thread calling an exported Velt function before anything started the executor
//! in Velt (#3085): the export's `spawn` must not make that thread worker 0. The task it spawns
//! runs once `main`'s thread runs the executor. A promise shared on such a thread is the off-task
//! hub's (std/lang/hooks/share_off.velt, #3782, #2196 J): one promise for every holder, on any
//! thread. Needs `VELT_ZIG` as tests/c_export.rs does, and runs on Unix (Windows links a package's
//! DLL, which can't call into the executable).

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

mod no_window;
#[allow(dead_code)]
mod reload_support;
#[allow(dead_code)]
mod runtime_support;
mod test_dir;
mod zig_env;

const HEADER: &str =
    "#include <stdint.h>\n\nint64_t early_run(void);\nint64_t early_start(void);\n";

/// `early_run` starts a thread on the export `early_worker` and joins it; `early_start` starts
/// one that nothing waits for, which calls the export a moment later.
const SOURCE: &str = r#"#include "early.h"
#include <pthread.h>
#include <unistd.h>

void *early_worker(void *arg);

int64_t early_run(void) {
  pthread_t t;
  void *r = 0;
  if (pthread_create(&t, 0, early_worker, 0) != 0) return -1;
  pthread_join(t, &r);
  return (int64_t)(intptr_t)r;
}

static void *call_later(void *arg) {
  usleep(20000);
  return early_worker(arg);
}

int64_t early_start(void) {
  pthread_t t;
  if (pthread_create(&t, 0, call_later, 0) != 0) return -1;
  pthread_detach(t);
  return 0;
}
"#;

const LIB: &str = r#"import { Ptr, export as cExport } from "velt/ffi";

declare c("early") function early_run(): i64;

// Still pending when `main` returns: the program waits for it, as Node waits for a pending timer.
async function child(): Promise<void> {
  await sleep(20);
  console.log("child ran");
}

/** Runs on the C library's thread: it spawns a task, which the executor runs later. */
@cExport("early_worker")
function worker(arg: Ptr<void> | null): Ptr<void> | null {
  console.log("export on the C thread");
  // A timer from the C thread, cleared at once: it must not need worker 0's block (#3085).
  clearTimeout(setTimeout(() => {}, 1000));
  spawn(child());
  return arg;
}

export function runEarly(): i64 {
  // SAFETY: it starts a thread on `early_worker` and joins it.
  return unsafe { early_run() };
}

// The module's initializer: the C thread spawns before `velt_main` started the executor.
runEarly();
"#;

/// `main`'s thread must still be worker 0: its `sleep` is the executor's (when the C thread had
/// started the executor, `main` ran off every worker and its `sleep` panicked in the runtime).
const MAIN: &str = r#"import { runEarly } from "early";

async function main() {
  console.log(`early ${typeof runEarly}`);
  await yieldNow();
  console.log("main");
  // A C thread calls back while the executor runs: its spawn is handed over the same way.
  runEarly();
  await sleep(5);
  console.log("slept");
}
"#;

/// A promise shared on the C library's thread (#3782): the export keeps a promise in two places.
/// No task is that thread's, so the share is the off-task hub's, made there and then: a task
/// awaits both holders and gets the one result, whatever task worker 0 runs meanwhile.
const SHARE_LIB: &str = r#"import { Ptr, export as cExport } from "velt/ffi";

declare c("early") function early_run(): i64;
declare c("early") function early_start(): i64;

async function later(): Promise<i64> {
  await sleep(1);
  return 7;
}

async function report(p: Promise<i64>, q: Promise<i64>): Promise<void> {
  console.log(`got ${await p} ${await q}`);
}

/** Runs on the C library's thread: `p` and `q` share one promise. */
@cExport("early_worker")
function worker(arg: Ptr<void> | null): Ptr<void> | null {
  const p = later();
  const q = p;
  spawn(report(p, q));
  return arg;
}

export function runEarly(): i64 {
  // SAFETY: it starts a thread on `early_worker` and joins it.
  return unsafe { early_run() };
}

export function startEarly(): i64 {
  // SAFETY: it starts a thread that calls `early_worker`.
  return unsafe { early_start() };
}
"#;

/// The C thread shares while `main`'s task waits in the C call that started it: the task current
/// on worker 0 is not the thread's.
const SHARE_BLOCKED: &str = r#"import { runEarly } from "early";

async function main() {
  await yieldNow();
  console.log("main");
  runEarly();
  await sleep(20);
  console.log("after");
}
"#;

/// The C thread shares on its own while `main` goes on and sleeps: whether worker 0 runs a task
/// or none at that moment, the share is the off-task hub's.
const SHARE_ASLEEP: &str = r#"import { startEarly } from "early";

async function main() {
  console.log("main");
  startEarly();
  await sleep(300);
  console.log("after");
}
"#;

/// The same share in the library's initializer: its C thread runs before the executor started.
const SHARE_BEFORE: &str = r#"import { runEarly } from "early";

async function main() {
  console.log(`after ${typeof runEarly}`);
}
"#;

/// Holders made on the C thread and holders made from them on tasks, awaited by two tasks at once:
/// one promise (`===` across all of them), whose body runs once, as in Node.
const MIXED_LIB: &str = r#"import { Ptr, export as cExport } from "velt/ffi";

declare c("early") function early_run(): i64;

async function later(): Promise<i64> {
  console.log("body ran");
  await sleep(10);
  return 7;
}

async function other(s: Promise<i64>, p: Promise<i64>): Promise<void> {
  console.log(`other got ${await s}`, s === p);
}

/** On a task: `q` shared again here, awaited here and by another task at once. */
async function report(p: Promise<i64>, q: Promise<i64>): Promise<void> {
  const r = q;
  console.log("same", p === q, q === r);
  const pp = p;
  spawn(other(r, pp));
  console.log(`spawned got ${await p} ${await q}`);
}

/** Runs on the C library's thread: `p` and `q` share one promise. */
@cExport("early_worker")
function worker(arg: Ptr<void> | null): Ptr<void> | null {
  const p = later();
  const q = p;
  spawn(report(p, q));
  return arg;
}

export function runEarly(): i64 {
  // SAFETY: it starts a thread on `early_worker` and joins it.
  return unsafe { early_run() };
}
"#;

const MIXED_MAIN: &str = r#"import { runEarly } from "early";

async function main() {
  runEarly();
  await sleep(50);
  console.log("main done");
}
"#;

/// A promise of an object shared on a C library's thread and awaited by two tasks, which may run
/// on two workers: each must get an object of its own (the transfer glue of a holder handed to
/// a task), as both count references to it at once.
const OBJECT_LIB: &str = r#"import { Ptr, export as cExport } from "velt/ffi";

declare c("early") function early_run(): i64;

class Bag {
  items: string[] = [String(1) + "x"];
}

const DONE = new Atomic<i64>(0);

async function make(): Promise<Bag> {
  await sleep(1);
  return new Bag();
}

/** Awaits the shared bag and holds it in arrays many times over. */
async function hammer(p: Promise<Bag>): Promise<void> {
  const b = await p;
  let held = 0;
  for (let i = 0; i < 200; i++) {
    const many: Bag[] = [];
    for (let j = 0; j < 1000; j++) {
      many.push(b);
    }
    held += many.length;
  }
  if (held === 200000 && b.items.length === 1) {
    DONE.add(1);
  }
}

/** Runs on the C library's thread: two holders of one promise, each handed to a task. */
@cExport("early_worker")
function worker(arg: Ptr<void> | null): Ptr<void> | null {
  const p = make();
  const q = p;
  spawn(hammer(p));
  spawn(hammer(q));
  return arg;
}

export function runEarly(): i64 {
  // SAFETY: it starts a thread on `early_worker` and joins it.
  return unsafe { early_run() };
}

export function done(): i64 {
  return DONE.load();
}
"#;

const OBJECT_MAIN: &str = r#"import { done, runEarly } from "early";

async function main() {
  for (let i = 0; i < 20; i++) {
    runEarly();
  }
  while (done() < 40) {
    await sleep(5);
  }
  console.log("hammered", done());
}
"#;

/// Two C threads share and drop promises at once (the off-task hub's table of originals, under
/// its lock): every block made is freed.
const RACE_LIB: &str = r#"import { Ptr, export as cExport } from "velt/ffi";

declare c("early") function early_race(n: i64): i64;

async function one(i: i64): Promise<i64> {
  return i;
}

/** Runs on each of the C library's threads at once. */
@cExport("early_racer")
function racer(arg: Ptr<void> | null): Ptr<void> | null {
  for (let i: i64 = 0; i < 300; i++) {
    const p = one(i);
    const q = p;
    const held = [p, q, q];
    if (held.length !== 3) {
      console.log("lost");
    }
  }
  return arg;
}

export function race(): i64 {
  // SAFETY: it starts two threads on `early_racer` and joins them.
  return unsafe { early_race(2) };
}
"#;

const RACE_MAIN: &str = r#"import { race } from "early";

async function main() {
  console.log("raced", race());
}
"#;

const RACE_HEADER: &str = "#include <stdint.h>\n\nint64_t early_race(int64_t n);\n";

/// `early_race` starts `n` threads on the export `early_racer` and joins them.
const RACE_SOURCE: &str = r#"#include "early.h"
#include <pthread.h>

void *early_racer(void *arg);

int64_t early_race(int64_t n) {
  pthread_t t[8];
  if (n > 8) n = 8;
  for (int64_t i = 0; i < n; i++) {
    if (pthread_create(&t[i], 0, early_racer, 0) != 0) return -1;
  }
  for (int64_t i = 0; i < n; i++) pthread_join(t[i], 0);
  return n;
}
"#;

/// `dir/early`, its C library, and `dir/app` (`main`), which allows it.
fn project(dir: &Path) -> PathBuf {
    project_with(dir, LIB, MAIN)
}

/// [`project`] with the library's `lib` and the app's `main`.
fn project_with(dir: &Path, lib: &str, main: &str) -> PathBuf {
    project_c(dir, lib, main, HEADER, SOURCE)
}

/// [`project_with`] with the C library's `header` and `source`.
fn project_c(dir: &Path, lib: &str, main: &str, header: &str, source: &str) -> PathBuf {
    let pkg = dir.join("early");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("native")).unwrap();
    std::fs::write(
        pkg.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"early\", version: \"0.1.0\", native: { c: { early: { sources: [\"native/early.c\"], headers: [\"native/early.h\"] } } } };\n",
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.velt"), lib).unwrap();
    std::fs::write(pkg.join("native/early.h"), header).unwrap();
    std::fs::write(pkg.join("native/early.c"), source).unwrap();
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"early\"],\n  dependencies: { early: { path: \"../early\" } },\n};\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.velt"), main).unwrap();
    app
}

/// A home whose zig cache is shared across tests, as tests/c_sources.rs's.
fn home(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    let shared = std::env::temp_dir().join("velt-test-c-sources-zig-cache");
    std::fs::create_dir_all(&shared).unwrap();
    let cache = home.join("cache").join("zig");
    std::fs::create_dir_all(&cache).unwrap();
    let _ = std::os::unix::fs::symlink(&shared, cache.join("build-cache"));
    home
}

/// Runs `velt args` in `dir`, killed after a minute (a hang fails the test instead of the run),
/// ten for a `build` (a release build of std with an empty cache took up to a minute on a loaded
/// machine): its exit code (`None` when killed) and output.
fn velt(dir: &Path, home: &Path, args: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .env_remove("VELT_THREADS")
        .env_remove("VELT_RESCUE")
        .envs(env.iter().copied())
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let limit = Duration::from_secs(if args.first() == Some(&"build") {
        600
    } else {
        60
    });
    let start = Instant::now();
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code();
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let o = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (code, text)
}

#[test]
fn a_spawn_on_a_c_thread_before_the_executor_started_leaves_main_on_worker_0() {
    let Some(_zig) = zig_env::zig("build C sources calling exported functions") else {
        return;
    };
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project(dir.path());
    // Every worker, one worker, and a lazy worker 0 the monitor may rescue.
    let modes: [&[(&str, &str)]; 3] = [
        &[],
        &[("VELT_THREADS", "1")],
        &[("VELT_THREADS", "1"), ("VELT_RESCUE", "1")],
    ];
    // Built first, outside the runs' limit: each run below finds the build current.
    let (code, out) = velt(&app, &home, &["build", "--release"], &[]);
    assert_eq!(code, Some(0), "{out}");
    for env in modes {
        let (code, out) = velt(&app, &home, &["run", "--release"], env);
        assert_eq!(code, Some(0), "{env:?}: {out}");
        let lines: Vec<&str> = out.lines().filter(|l| !l.starts_with("warning:")).collect();
        let count = |l: &str| lines.iter().filter(|x| **x == l).count();
        // One spawn from the initializer's C thread (before the executor started), one from a C
        // thread during `main`; both children still sleep when `main` returns, and the program waits.
        assert_eq!(count("export on the C thread"), 2, "{out}");
        assert_eq!(count("child ran"), 2, "{out}");
        for want in ["early function", "main", "slept"] {
            assert_eq!(count(want), 1, "{want:?}: {out}");
        }
        let at = |l: &str| lines.iter().position(|x| *x == l);
        assert!(at("main") < at("slept"), "{out}");
    }
}

#[test]
fn a_promise_shared_on_a_c_thread_is_one_promise_for_every_holder() {
    let Some(_zig) = zig_env::zig("build C sources calling exported functions") else {
        return;
    };
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let in_initializer = format!("{SHARE_LIB}\nrunEarly();\n");
    let cases = [
        ("blocked", SHARE_LIB, SHARE_BLOCKED, "after"),
        ("asleep", SHARE_LIB, SHARE_ASLEEP, "after"),
        (
            "before",
            in_initializer.as_str(),
            SHARE_BEFORE,
            "after function",
        ),
    ];
    for (name, lib, main, last) in cases {
        let app = project_with(&dir.path().join(name), lib, main);
        let (code, out) = velt(&app, &home, &["build", "--release"], &[]);
        assert_eq!(code, Some(0), "{name}: {out}");
        for env in [&[][..], &[("VELT_THREADS", "1")][..]] {
            let (code, out) = velt(&app, &home, &["run", "--release"], env);
            assert_eq!(code, Some(0), "{name} {env:?}: {out}");
            let lines: Vec<&str> = out.lines().collect();
            assert_eq!(
                lines.iter().filter(|l| **l == "got 7 7").count(),
                1,
                "{name} {env:?}: {out}"
            );
            assert!(lines.contains(&last), "{name} {env:?}: {out}");
            if name != "before" {
                let at = |l: &str| lines.iter().position(|x| *x == l);
                assert!(at("main") < at("got 7 7"), "{name} {env:?}: {out}");
                assert!(at("got 7 7") < at(last), "{name} {env:?}: {out}");
            }
        }
    }
}

#[test]
fn holders_made_on_a_c_thread_and_on_tasks_are_one_promise() {
    let Some(_zig) = zig_env::zig("build C sources calling exported functions") else {
        return;
    };
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project_with(&dir.path().join("mixed"), MIXED_LIB, MIXED_MAIN);
    let (code, out) = velt(&app, &home, &["build"], &[]);
    assert_eq!(code, Some(0), "{out}");
    for env in [&[][..], &[("VELT_THREADS", "1")][..]] {
        let (code, out) = velt(&app, &home, &["run"], env);
        assert_eq!(code, Some(0), "{env:?}: {out}");
        let lines: Vec<&str> = out.lines().collect();
        for l in [
            "same true true",
            "spawned got 7 7",
            "other got 7 true",
            "main done",
        ] {
            assert!(lines.contains(&l), "{l}, {env:?}: {out}");
        }
        let runs = lines.iter().filter(|l| **l == "body ran").count();
        assert_eq!(runs, 1, "{env:?}: {out}");
    }
}

#[test]
fn a_shared_object_promise_awaited_on_two_workers_gives_each_its_own_object() {
    let Some(_zig) = zig_env::zig("build C sources calling exported functions") else {
        return;
    };
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project_with(&dir.path().join("object"), OBJECT_LIB, OBJECT_MAIN);
    for profile in [&["build"][..], &["build", "--release"][..]] {
        let (code, out) = velt(&app, &home, profile, &[]);
        assert_eq!(code, Some(0), "{profile:?}: {out}");
        let run = if profile.len() == 1 {
            vec!["run"]
        } else {
            vec!["run", "--release"]
        };
        let env = [("VELT_THREADS", "4"), ("VELT_RT_DEBUG_ALLOC", "1")];
        for round in 0..5 {
            let (code, out) = velt(&app, &home, &run, &env);
            assert_eq!(code, Some(0), "{profile:?} run {round}: {out}");
            assert!(
                out.contains("hammered 40"),
                "{profile:?} run {round}: {out}"
            );
            assert!(
                !out.contains("velt debug-alloc:"),
                "{profile:?} run {round}: {out}"
            );
        }
    }
}

/// The block counters of a debug build's run (`VELT_RC_STATS=1`): made, freed.
fn blocks(out: &str) -> (u64, u64) {
    let at = out
        .find("blocks=")
        .unwrap_or_else(|| panic!("no counters: {out}"));
    let rest = &out[at + "blocks=".len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '/')
        .unwrap_or(rest.len());
    let (made, freed) = rest[..end].split_once('/').unwrap();
    (made.parse().unwrap(), freed.parse().unwrap())
}

#[test]
fn shares_and_drops_on_two_c_threads_at_once_free_every_block() {
    let Some(_zig) = zig_env::zig("build C sources calling exported functions") else {
        return;
    };
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project_c(
        &dir.path().join("race"),
        RACE_LIB,
        RACE_MAIN,
        RACE_HEADER,
        RACE_SOURCE,
    );
    let (code, out) = velt(&app, &home, &["build"], &[]);
    assert_eq!(code, Some(0), "{out}");
    for _ in 0..3 {
        let (code, out) = velt(&app, &home, &["run"], &[("VELT_RC_STATS", "1")]);
        assert_eq!(code, Some(0), "{out}");
        assert!(out.contains("raced 2"), "{out}");
        let (made, freed) = blocks(&out);
        assert_eq!(made, freed, "{out}");
    }
}
