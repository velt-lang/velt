//! WebAssembly programs on several threads (`--target wasm32-unknown-unknown-threads`,
//! docs/internals/design/wasm-threads.md) under node, whose worker threads stand in for a browser's
//! Web Workers: each program of tests/wasm_threads/ built once and run on 1, 2, 4 and 8 workers.
//! The programs check their own totals, which hold for any order of the threads, and the ones that
//! must run at once start their tasks at a common line.
//!
//! Needs what the browser goldens need (tests/wasm_goldens.rs).

mod no_window;
mod wasm_tools;
mod work_dir;

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

const TARGET: &str = "wasm32-unknown-unknown-threads";

/// `name` of tests/wasm_threads/ built with `flags`: its module, with the glue beside it. `None`
/// where a tool is missing (tests/missing_tool says whether that is a failure).
fn module(name: &str, flags: &[&str]) -> Option<PathBuf> {
    if let Some(missing) = wasm_tools::missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping {name}");
        return None;
    }
    let root = wasm_tools::root();
    // The runtime of the one-thread builds serves these too.
    wasm_tools::build_runtime(&root, "wasm32-unknown-unknown");
    let dir = work_dir::work_dir(&root, "wasm-threads").join(format!(
        "{name}{}-{}",
        flags.concat(),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("work dir");
    let module = dir.join(format!("{name}.wasm"));
    // The program with the scripts beside it.
    wasm_tools::copy_dir(&root.join("crates/veltc/tests/wasm_threads"), &dir);
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(&dir)
        .args(["build", "--target", TARGET])
        .args(flags)
        .arg(format!("{name}.velt"))
        .arg("-o")
        .arg(&module)
        .output()
        .expect("run velt");
    assert!(
        built.status.success(),
        "{name}:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    Some(module)
}

/// One run of `module` on `workers` workers by `script`, a file beside it; a program that waits for ever is stopped and fails.
fn run(module: &Path, script: &str, workers: usize) -> Output {
    let mut child = no_window::command("node")
        .arg(wasm_tools::for_node(&module.with_file_name(script)))
        .arg(wasm_tools::for_node(module))
        .env("VELT_THREADS", workers.to_string())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run node");
    let start = Instant::now();
    while child.try_wait().expect("node").is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("node");
            panic!("{module:?} on {workers} workers still ran after a minute: {out:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    child.wait_with_output().expect("node")
}

/// `name` prints `want(workers)` and exits with `code` on each number of workers, `times` over: a
/// fault of the order of threads shows in some runs only.
fn check(name: &str, workers: &[usize], times: usize, code: i32, want: impl Fn(usize) -> String) {
    check_by("velt_threads.mjs", name, workers, times, code, want);
}

/// [`check`], run by `script`: the glue itself, or a page's script of tests/wasm_threads/.
fn check_by(
    script: &str,
    name: &str,
    workers: &[usize],
    times: usize,
    code: i32,
    want: impl Fn(usize) -> String,
) {
    for flags in [&[][..], &["--release"]] {
        let Some(module) = module(name, flags) else {
            return;
        };
        for &n in workers {
            for _ in 0..times {
                let out = run(&module, script, n);
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                assert_eq!(text, want(n), "{name} {flags:?} on {n} workers");
                assert_eq!(
                    out.status.code(),
                    Some(code),
                    "{name} {flags:?} on {n} workers"
                );
            }
        }
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
}

#[test]
fn additions_from_every_worker_add_up() {
    check("atomic", &[1, 2, 4, 8], 10, 0, |n| {
        let on: Vec<String> = (0..n).map(|i| i.to_string()).collect();
        format!("{n} workers, ran on {}, total true\n", on.join(","))
    });
}

/// A `Mutex`, channels between workers and what they carry, at once. Worker 0 sleeps in its host's
/// event loop between them: a wake that the monitor's look at its reactor took left it there, in
/// one run of four.
#[test]
fn a_mutex_and_channels_lose_nothing() {
    check("races", &[1, 2], 5, 0, |_| "true true true true\n".into());
    check("races", &[8], 25, 0, |_| "true true true true\n".into());
}

/// Values made on one worker and freed on another, while the memory grows: an engine tells a thread
/// late of memory another one added, which stopped about one run in five on 8 workers in a copy.
#[test]
fn values_are_freed_on_other_workers_while_memory_grows() {
    check("frees", &[1, 2, 8], 25, 0, |_| "true\n".into());
}

/// Another worker's lines after `velt_main` returned to its host, long before the program ends: the
/// flush at its end shut the others out of stdout.
#[test]
fn every_worker_prints_to_the_end() {
    check("prints", &[1, 4], 5, 0, |_| {
        (0..20).map(|k| format!("line {k}\n")).collect()
    });
}

#[test]
fn sleeps_and_timers_on_every_worker() {
    check("timers", &[4], 3, 0, |_| "11 22 30 true\ntimer\n".into());
}

/// A panic and `process.exit` on another worker end the program, with worker 0 asleep or busy.
#[test]
fn an_end_on_another_worker_is_the_programs() {
    check("panic", &[2, 4], 3, 101, |_| {
        "on worker 1\npanic: index out of bounds: the len is 2 but the index is 2 at panic.velt:5:15\n".into()
    });
    check("exit", &[2, 4], 3, 7, |_| "leaving\n".into());
}

/// `main` and a task that waits for a host's promise stay where the promise is.
#[test]
fn a_hosts_promise_keeps_its_task_on_worker_0() {
    check_by("drive.mjs", "host_stays", &[1, 4], 10, 0, |_| {
        "500 200 0\n".into()
    });
    // Woken many at once, so that idle workers take from worker 0's queue.
    check_by("drive.mjs", "host_moves", &[4], 10, 0, |_| {
        "0 320 true\n".into()
    });
}

/// Another worker awaits a host's promise, or drops it: worker 0 waits for it all the same.
#[test]
fn a_hosts_promise_is_awaited_from_another_worker() {
    check_by("drive.mjs", "host_away", &[2, 4], 10, 0, |_| {
        "100 600 200 100 100 850 100 600\n".into()
    });
}

#[test]
fn a_host_function_off_worker_0_stops_the_program() {
    check_by("drive.mjs", "off_zero", &[2, 4], 3, 101, |_| {
        "panic: host function page.later is called off worker 0, which alone may call the host's \
         functions: give its task to worker 0, spawn(task, { worker: 0 })\n"
            .into()
    });
}
