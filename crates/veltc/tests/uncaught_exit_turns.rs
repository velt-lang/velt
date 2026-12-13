//! An uncaught rejection's report ends the program before the next timer's or immediate's
//! callback runs (#4854): the golden `std/promise_in_state_immediates` leaves a rejection in
//! module state in one immediate, and the second immediate, which would claim it, must not run
//! once the report began. The decision that reports takes the entry off the executor's list,
//! then hands the exit to worker 0; a turn granted meanwhile on another worker ran its callback
//! before the exit (std/lang/hooks/sched_node_handed.velt `pending`). One run in 25 printed
//! `second` on Windows, one in 250 on Linux, so the program runs many times.

use std::path::Path;

use no_window::command;

mod no_window;
mod test_dir;

const GOLDEN: &str = "../../tests/golden/std/promise_in_state_immediates";

/// Runs with the default workers: the race needs another worker to run the granted turn.
const RUNS: u32 = 200;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(ext: &str) -> String {
    std::fs::read_to_string(manifest().join(format!("{GOLDEN}.{ext}")))
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn no_callback_runs_after_the_uncaught_report() {
    let dir = test_dir::TestDir::new();
    let exe = dir
        .path()
        .join(if cfg!(windows) { "prog.exe" } else { "prog" });
    let build = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(manifest().join(format!("{GOLDEN}.velt")))
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let (want, code) = (read("out"), read("code"));
    let code: i32 = code.trim().parse().unwrap();
    let mut wrong = vec![];
    for run in 0..RUNS {
        let out = command(&exe).env_remove("VELT_THREADS").output().unwrap();
        let got = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        if got != want || out.status.code() != Some(code) {
            wrong.push(format!("run {run}: {:?} {got:?}", out.status.code()));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {RUNS} runs differ from {GOLDEN}.out (exit {code}):\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
