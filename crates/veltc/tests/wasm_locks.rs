//! A `Mutex` and an `RwLock` on WebAssembly lock with std's code, as natively (#4079): no runtime
//! has a lock. On the one thread a lock that would wait is its own, taken again in its callback:
//! std's one-thread `wordWait` (std/lang/hooks/word_wait_none.velt, `#word-wait`) stops the
//! program with a deadlock's panic, where a native program would wait forever. Each program in
//! tests/wasm_locks runs on wasm32-wasip1 (wasmtime) and on a JS host (Node).

use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

mod no_window;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

const TARGETS: &[(&str, &str)] = &[
    ("wasm32-wasip1", "wasmtime"),
    ("wasm32-unknown-unknown", "node"),
];

const DEADLOCK: &str = "panic: deadlock: a lock taken again while its callback runs";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `velt run --target <target> tests/wasm_locks/<file>` in a directory of its own, stopped after
/// two minutes: a lock that spins instead of panicking fails the test rather than hanging it.
fn run(target: &str, file: &str) -> Output {
    let tmp = test_dir::TestDir::new();
    let src = repo().join("crates/veltc/tests/wasm_locks").join(file);
    let mut child = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "--target", target])
        .arg(&src)
        .current_dir(tmp.path())
        .env("VELT_STD", repo().join("std"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run velt");
    let start = Instant::now();
    while child.try_wait().expect("wait for velt").is_none() {
        if start.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{target} {file}: still running after two minutes");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    child.wait_with_output().expect("velt's output")
}

/// The targets whose tools this machine has, each with its runtime built.
fn targets() -> Vec<&'static str> {
    let mut out = vec![];
    for (target, runner) in TARGETS {
        if let Some(missing) = wasm_tools::missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping the locks on {target}");
            continue;
        }
        wasm_tools::build_runtime(&repo(), target);
        out.push(*target);
    }
    out
}

#[test]
fn locks_run_on_the_one_thread() {
    for target in targets() {
        let o = run(target, "locks.velt");
        let out = String::from_utf8_lossy(&o.stdout);
        assert!(
            o.status.success() && out == "3\n2\n4\n1\n",
            "{target}: exit {:?}\n{out}{}",
            o.status,
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// A `with` that locks its own `Mutex` again, a `read` and a `write` inside a `write` of the same
/// `RwLock`: each panics (exit 101) at the lock, before anything after it runs.
#[test]
fn a_lock_taken_again_in_its_callback_is_a_deadlock_s_panic() {
    for target in targets() {
        for file in [
            "mutex_again.velt",
            "rw_read_in_write.velt",
            "rw_write_in_write.velt",
        ] {
            let o = run(target, file);
            let (out, err) = (
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr),
            );
            assert!(
                o.status.code() == Some(101) && err.contains(DEADLOCK) && !out.contains("not reached"),
                "{target} {file}: exit {:?}\n{out}{err}",
                o.status
            );
        }
    }
}
