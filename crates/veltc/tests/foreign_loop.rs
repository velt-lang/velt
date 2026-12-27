//! A foreign event loop hosting the executor on the first thread (#2187 step 9, velt/task's
//! `ForeignLoop`, docs/internals/design/foreign-loop.md): a package's C `sources` (foreign_loop/
//! fl.c) run a `poll` loop that owns the thread, as a GUI toolkit's or a game's does, and call
//! `ForeignLoop.runReady()` only when the executor asked for it (its wake, its descriptor, its
//! timeout); an event goes to its handler alone. The program (foreign_loop/main.velt) checks that
//! timers, a socket, wakes from another worker and from a C thread, an event handler's task and
//! its awaits, a nested (modal) loop, `process.exit`, a `main` that returns first and one that
//! throws all work while the loop runs, and that its misuses stop the program with a message:
//! with each wake (a descriptor, a C callback, none: the loop polls `ForeignLoop.fd()`), with one
//! worker, several, and a lazy worker 0, in debug (with the checking allocator) and release
//! builds. The relay and the descriptor are Linux's and macOS's
//! (std/lang/hooks/foreign_loop_linux.velt, foreign_loop_darwin.velt). These tests need
//! `VELT_ZIG` as tests/c_sources.rs's do.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
mod zig_env;
mod zig_home;

const HEADER: &str = include_str!("foreign_loop/fl.h");
const SOURCE: &str = include_str!("foreign_loop/fl.c");
const LIB: &str = include_str!("foreign_loop/lib.velt");
const MAIN: &str = include_str!("foreign_loop/main.velt");

/// `dir/fl`, the foreign loop's package, and `dir/app` (`main`), which allows it.
fn project(dir: &Path) -> PathBuf {
    let pkg = dir.join("fl");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("native")).unwrap();
    std::fs::write(
        pkg.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"fl\", version: \"0.1.0\", native: { c: { fl: { sources: [\"native/fl.c\"], headers: [\"native/fl.h\"] } } } };\n",
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.velt"), LIB).unwrap();
    std::fs::write(pkg.join("native/fl.h"), HEADER).unwrap();
    std::fs::write(pkg.join("native/fl.c"), SOURCE).unwrap();
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"fl\"],\n  dependencies: { fl: { path: \"../fl\" } },\n};\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.velt"), MAIN).unwrap();
    app
}

/// `cmd` without the variables of the executor this file sets per run, which the test's own
/// environment may have: called before the run's own are set (a later `env_remove` would drop
/// those too).
fn executor_env_cleared(mut cmd: Command) -> Command {
    for name in [
        "VELT_THREADS",
        "VELT_SCHED_LEAD",
        "VELT_RESCUE",
        "VELT_RC_STATS",
        "VELT_SCHED_HANDLE_PAUSE",
    ] {
        cmd.env_remove(name);
    }
    cmd
}

/// Runs `cmd`, killed after `limit` (a hang fails the test instead of the run): its exit code
/// (`None` when killed) and output.
fn run(mut cmd: Command, limit: Duration) -> (Option<i32>, String, String) {
    let mut child = cmd
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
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
        std::thread::sleep(Duration::from_millis(20));
    };
    let o = child.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    (code, out, err)
}

/// The program built in `app` (`--release` or not) as `out`.
fn build(app: &Path, home: &Path, release: bool, out: &Path) {
    let mut cmd = executor_env_cleared(no_window::command(env!("CARGO_BIN_EXE_velt")));
    cmd.arg("build").arg("-o").arg(out);
    if release {
        cmd.arg("--release");
    }
    cmd.current_dir(app)
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"));
    let (code, out, err) = run(cmd, Duration::from_secs(600));
    assert_eq!(
        code,
        Some(0),
        "velt build (release: {release}):\n{out}{err}"
    );
}

const ALL: &str = "a timer while the loop waits, on the first thread: true
a socket read on the first thread: hello, true
woken by another worker: 5050
in the modal loop, on the first thread: true
the modal loop returned: true
a C thread's task on the first thread: true
a C thread's task on the last worker: true
event 7 handled on the first thread: true
event 7's task awaited on the first thread: true
the loop returned: true
a late wake: -1
";

/// What `throw` and the misuses print before they stop.
const THROWS: &str = "main throws while the loop runs\n";

/// The scenarios: their argument, exit code, output, a line of stderr (empty: any) and whether
/// they need several workers (`misuse-run` runs `run` on another worker than the first).
const SCENARIOS: &[(&str, i32, &str, &str, bool)] = &[
    ("all", 0, ALL, "", false),
    ("exit", 3, "exiting while the loop runs\n", "", false),
    (
        "leave",
        0,
        "main returns\nevent 9 handled on the first thread: true\nevent 9's task awaited on the first thread: true\nthe loop returned after main: true\n",
        "",
        false,
    ),
    (
        "order",
        0,
        "the second loop returned inside the first\nthe first loop returned\n",
        "",
        false,
    ),
    (
        "polls",
        0,
        "5 steps, 0 turns that ran one uncounted, some that ran none: true\n",
        "",
        false,
    ),
    (
        "shared",
        0,
        "the loop and the tasks pushed all: true\n",
        "",
        true,
    ),
    (
        "waits",
        0,
        "the tasks go on while the loop waits in C, after an async call: true, between a handler's calls: true\n",
        "",
        true,
    ),
    (
        "owned",
        0,
        "C's own loop ended: true, the tasks added 20\n",
        "",
        true,
    ),
    ("throw", 1, THROWS, "Uncaught Error: boom", false),
    (
        "misuse-run",
        101,
        "",
        "ForeignLoop.run: not on the first thread: call it from a task spawned `{ on: firstThread }`",
        true,
    ),
    (
        "misuse-poll",
        101,
        "",
        "ForeignLoop.runReady: a task's code entered this loop itself: enter it with ForeignLoop.run",
        false,
    ),
    ("misuse-thread", 101, "", "ForeignLoop.runReady: not on the first thread", false),
    (
        "misuse-none",
        101,
        "",
        "ForeignLoop.runReady: no ForeignLoop.run has run a loop yet",
        false,
    ),
];

/// The workers: several (the machine's cores; at least two), one, one with the stall monitor (a
/// lazy worker 0); and one and several with a wake that brings no work coming in as worker 0 goes
/// back to the loop (std/lang/hooks/sched_debug.velt's window `hosting`, with the counters on), as
/// the end of a `main` the monitor moved to a spare does (#4677): the loop is still woken for what
/// comes next (an event handler's task, another worker's wake).
const WORKERS: &[&[(&str, &str)]] = &[
    &[("VELT_THREADS", "4")],
    &[("VELT_THREADS", "1")],
    // The worker in the outer reactor (sched_lead.velt): the others sleep on their park words.
    &[("VELT_THREADS", "4"), ("VELT_SCHED_LEAD", "1")],
    &[("VELT_THREADS", "1"), ("VELT_RESCUE", "1")],
    &[
        ("VELT_THREADS", "1"),
        ("VELT_RC_STATS", "1"),
        ("VELT_SCHED_HANDLE_PAUSE", "hosting"),
    ],
    &[
        ("VELT_THREADS", "4"),
        ("VELT_RC_STATS", "1"),
        ("VELT_SCHED_HANDLE_PAUSE", "hosting"),
    ],
];

#[test]
fn a_foreign_loop_hosts_the_executor_on_the_first_thread() {
    let Some(_zig) = zig_env::zig("build a foreign loop's C sources") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    for release in [false, true] {
        let exe = dir
            .path()
            .join(if release { "fl-release" } else { "fl-debug" });
        build(&app, &home, release, &exe);
        for wake in ["descriptor", "callback", "none"] {
            for (scenario, want_code, want, want_err, several) in SCENARIOS {
                for workers in WORKERS {
                    if *several && workers.contains(&("VELT_THREADS", "1")) {
                        continue;
                    }
                    let mut cmd = executor_env_cleared(Command::new(&exe));
                    cmd.args([wake, scenario]);
                    if !release {
                        cmd.env("VELT_DEBUG_ALLOC", "1");
                    }
                    cmd.envs(workers.iter().copied());
                    let (code, out, err) = run(cmd, Duration::from_secs(60));
                    let what = format!("release {release}, {wake} {scenario}, {workers:?}");
                    assert_eq!(code, Some(*want_code), "{what}:\n{out}{err}");
                    assert_eq!(out, *want, "{what}:\n{err}");
                    assert!(err.contains(want_err), "{what}: stderr:\n{err}");
                }
            }
        }
    }
}
