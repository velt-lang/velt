//! A foreign event loop hosting the executor on the first thread (#2187 step 9, velt/task's
//! `ForeignLoop`, docs/internals/design/foreign-loop.md): a package's C `sources` (foreign_loop/
//! fl.c) run a `poll` loop that owns the thread, as a GUI toolkit's or a game's does, and call
//! `ForeignLoop.runReady()` whenever they wake. The program (foreign_loop/main.velt) checks that
//! timers, a socket, wakes from another worker and from a C thread, awaits in an event handler's
//! task, a nested (modal) loop, `process.exit` and a `main` that returns first all work while the
//! loop runs, with each wake (a descriptor, a C callback, none: the loop polls `ForeignLoop.fd()`),
//! with one worker, several, and a lazy worker 0, in debug (with the checking allocator) and
//! release builds. Linux only for now: the relay and the descriptor are Linux's
//! (std/lang/hooks/foreign_loop_linux.velt). These tests need `VELT_ZIG` as tests/c_sources.rs's
//! do.

#![cfg(target_os = "linux")]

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

/// Runs `cmd`, killed after `limit` (a hang fails the test instead of the run): its exit code
/// (`None` when killed) and output.
fn run(mut cmd: Command, limit: Duration) -> (Option<i32>, String, String) {
    let mut child = cmd
        .env_remove("VELT_THREADS")
        .env_remove("VELT_RESCUE")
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
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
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
runReady() under a poll: -1
a task queued before runReady() under a poll
a C thread's task on the first thread: true
event 7 handled on the first thread: true
event 7's task awaited on the first thread: true
the loop returned: true
";

/// The scenarios: their argument, exit code and output.
const SCENARIOS: &[(&str, i32, &str)] = &[
    ("all", 0, ALL),
    ("exit", 3, "exiting while the loop runs\n"),
    ("leave", 0, "main returns\nevent 9 handled on the first thread: true\nevent 9's task awaited on the first thread: true\nthe loop returned after main: true\n"),
];

/// The workers: several (the machine's cores; at least two), one, one with the stall monitor (a
/// lazy worker 0).
const WORKERS: &[&[(&str, &str)]] = &[
    &[("VELT_THREADS", "4")],
    &[("VELT_THREADS", "1")],
    &[("VELT_THREADS", "1"), ("VELT_RESCUE", "1")],
];

#[test]
fn a_foreign_loop_hosts_the_executor_on_the_first_thread() {
    let Some(_zig) = zig_env::zig("build a foreign loop's C sources") else {
        return;
    };
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project(dir.path());
    for release in [false, true] {
        let exe = dir
            .path()
            .join(if release { "fl-release" } else { "fl-debug" });
        build(&app, &home, release, &exe);
        for wake in ["descriptor", "callback", "none"] {
            for (scenario, want_code, want) in SCENARIOS {
                for workers in WORKERS {
                    let mut cmd = Command::new(&exe);
                    cmd.args([wake, scenario]);
                    if !release {
                        cmd.env("VELT_RT_DEBUG_ALLOC", "1");
                    }
                    cmd.envs(workers.iter().copied());
                    let (code, out, err) = run(cmd, Duration::from_secs(60));
                    let what = format!("release {release}, {wake} {scenario}, {workers:?}");
                    assert_eq!(code, Some(*want_code), "{what}:\n{out}{err}");
                    assert_eq!(out, *want, "{what}:\n{err}");
                }
            }
        }
    }
}
