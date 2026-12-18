//! The Windows relay of a foreign loop (#2187 step 9, std/lang/hooks/foreign_loop_win32.velt),
//! with goldens of tests/golden/lang/foreign_loop_windows run in settings the golden harness has
//! no way to give (#4922):
//! - `rearm` with one worker (its timer is worker 0's) and the relay held between its read of the
//!   deadline and its wait on the port (`VELT_SCHED_HANDLE_PAUSE=relay`, which only a counted run
//!   reads, sched_debug.velt). Worker 0 arms it with the timer's deadline meanwhile, and the relay
//!   then waits with the deadline it read (none): only the kick `arm` posts makes it look again.
//!   Without it the loop's event is never set and the program prints `no wake`.
//! - `busy_loop` with two workers and the scheduler's view (`VELT_SCHED_DEBUG`), whose lines count
//!   the stall monitor's turns of a stalled worker's reactor (`turns=`). The loop computes after
//!   each wake for 600 ms, worker 0's park word down; the monitor took it for stalled and turned
//!   its reactor at each 1 ms tick of that (785 to 3,942 turns a run), taking the wakes the relay
//!   waits for (the loop then waited for good in about half the runs). It leaves worker 0 alone
//!   there now: most runs have no turn at all; on a loaded machine a few dozen, of workers stalled
//!   for a moment, were seen. More than `MOST_TURNS`, half a frame's ticks, fails.

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Output;

use no_window::command;

mod no_window;
mod test_dir;

/// The most turns of a stalled worker's reactor a run of `busy_loop` may show (module docs).
const MOST_TURNS: u64 = 300;

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/golden/lang/foreign_loop_windows"
);

/// Golden `name` built in `dir` (with the package's manifest and lock file): the program, and
/// the output the golden wants.
fn build(dir: &Path, name: &str) -> (PathBuf, String) {
    for f in ["package.velt", "velt.lock.json"] {
        std::fs::copy(format!("{GOLDEN}/{f}"), dir.join(f)).unwrap();
    }
    std::fs::copy(
        format!("{GOLDEN}/{name}.velt"),
        dir.join(format!("{name}.velt")),
    )
    .unwrap();
    let exe = dir.join(format!("{name}.exe"));
    let built = command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", &format!("{name}.velt"), "-o"])
        .arg(&exe)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let want = std::fs::read_to_string(format!("{GOLDEN}/{name}.out"))
        .unwrap()
        .replace("\r\n", "\n");
    (exe, want)
}

/// `exe` run with the executor's settings `env` and no others of the caller's.
fn run(exe: &Path, env: &[(&str, &str)]) -> Output {
    let mut cmd = command(exe);
    cmd.env_remove("VELT_RESCUE")
        .env_remove("VELT_SCHED_LEAD")
        .env_remove("VELT_SCHED_HANDLE_PAUSE")
        .env_remove("VELT_SCHED_DEBUG");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

#[test]
fn a_relay_armed_again_while_it_waits_is_kicked_to_read_the_new_deadline() {
    let dir = test_dir::TestDir::new();
    let (exe, want) = build(dir.path(), "rearm");
    for i in 0..3 {
        let o = run(
            &exe,
            &[
                ("VELT_THREADS", "1"),
                ("VELT_RC_STATS", "1"),
                ("VELT_SCHED_HANDLE_PAUSE", "relay"),
            ],
        );
        let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        assert!(
            o.status.code() == Some(0) && out == want,
            "run {i}: exit {:?}, stdout {out:?}, stderr {}",
            o.status.code(),
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

#[test]
fn the_stall_monitor_leaves_worker_0_alone_in_the_foreign_loop() {
    let dir = test_dir::TestDir::new();
    let (exe, want) = build(dir.path(), "busy_loop");
    for i in 0..2 {
        let o = run(&exe, &[("VELT_THREADS", "2"), ("VELT_SCHED_DEBUG", "50")]);
        let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        let err = String::from_utf8_lossy(&o.stderr);
        // The view's last line: the counts at the end.
        let turns = err
            .lines()
            .rev()
            .find_map(|l| l.split_whitespace().find_map(|w| w.strip_prefix("turns=")))
            .and_then(|n| n.parse::<u64>().ok());
        assert!(
            o.status.code() == Some(0) && out == want && turns.is_some_and(|n| n <= MOST_TURNS),
            "run {i}: exit {:?}, stdout {out:?}, monitor turns {turns:?}",
            o.status.code()
        );
    }
}

#[test]
fn a_slow_turn_of_the_foreign_loop_keeps_its_timers_on_the_first_thread() {
    let dir = test_dir::TestDir::new();
    let (exe, want) = build(dir.path(), "slow_turn");
    let o = run(&exe, &[("VELT_THREADS", "2")]);
    let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    assert!(
        o.status.code() == Some(0) && out == want,
        "exit {:?}, stdout {out:?}, stderr {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
}
