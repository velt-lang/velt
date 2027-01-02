//! A lock a WebAssembly program takes again while it holds it (crates/veltc/tests/wasm_deadlock):
//! with one thread nothing else can release it, so the program stops with a panic and exit code
//! 101 (std/lang/hooks/mutex_slow.velt, rw_read.velt, rw_write.velt), as the runtime's lock did,
//! instead of waiting forever. Natively a `Mutex`'s thread waits in a release build, so these are not
//! goldens of every target. Each run is killed after [`LIMIT`]: a program that waits fails the test instead of
//! hanging it.

use std::io::Read;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::wasm_tools::{build_runtime, missing_tools, root};

/// Longer than a debug build and run take on a busy machine; a waiting program spins until then.
const LIMIT: Duration = Duration::from_secs(300);

/// Each program, the message it stops with.
const CASES: [(&str, &str); 4] = [
    (
        "mutex_again",
        "deadlock: `with` on a `Mutex` inside its own `with` callback",
    ),
    (
        "rwlock_write_again",
        "deadlock: `write` on an `RwLock` inside its own `write` callback",
    ),
    (
        "rwlock_read_in_write",
        "deadlock: `read` on an `RwLock` inside its own `write` callback",
    ),
    (
        "rwlock_write_in_read",
        "deadlock: `write` on an `RwLock` inside its own `read` callback",
    ),
];

#[test]
fn a_lock_taken_again_by_its_holder_stops_on_webassembly() {
    let root = root();
    let dir = root.join("crates/veltc/tests/wasm_deadlock");
    for (target, runner, release) in [
        ("wasm32-wasip1", "wasmtime", false),
        ("wasm32-wasip1", "wasmtime", true),
        ("wasm32-unknown-unknown", "node", false),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping the deadlocks on {target}");
            continue;
        }
        build_runtime(&root, target);
        let work = crate::own_build_dir(&root, "golden-work-deadlock", target);
        for (name, message) in CASES {
            let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
            cmd.args(["run", "--target", target]);
            if release {
                cmd.arg("--release");
            }
            // Its own process group, so that a timeout stops the runner `velt run` starts too.
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
            let mut child = cmd
                .arg(dir.join(format!("{name}.velt")))
                .current_dir(&work)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("run velt");
            let what = format!(
                "{name} on {target}{}",
                if release { " --release" } else { "" }
            );
            let started = Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait().expect("wait for velt") {
                    break status;
                }
                if started.elapsed() > LIMIT {
                    kill_tree(&mut child);
                    panic!("{what}: still running after {LIMIT:?} (it waits for itself)");
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let (mut out, mut err) = (String::new(), String::new());
            let _ = child
                .stdout
                .take()
                .expect("stdout")
                .read_to_string(&mut out);
            let _ = child
                .stderr
                .take()
                .expect("stderr")
                .read_to_string(&mut err);
            let err = err.replace("\r\n", "\n");
            assert_eq!(status.code(), Some(101), "{what}: {status:?}\n{err}");
            assert_eq!(out.replace("\r\n", "\n"), "before\n", "{what}\n{err}");
            assert!(
                err.lines().any(|l| l == format!("panic: {message}")),
                "{what}: no `panic: {message}` in\n{err}"
            );
        }
        let _ = std::fs::remove_dir_all(&work);
    }
}

/// Stops `velt run` and the runner it started (wasmtime, node), which would otherwise go on
/// spinning and hold the test's output open.
fn kill_tree(child: &mut std::process::Child) {
    let pid = child.id().to_string();
    #[cfg(windows)]
    let _ = std::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid])
        .output();
    #[cfg(unix)]
    let _ = std::process::Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .output();
    let _ = child.kill();
    let _ = child.wait();
}
