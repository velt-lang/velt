//! The worker that waits for Node's timer order under the executor in Velt with several workers
//! (std/lang/hooks/sched_order_wait.velt, #4521): a worker that runs tasks instead of parking wakes
//! a sleeping one to take that role over only once the order's time is near (white-box:
//! std_unix/lang/hooks/sched_order_wait.test.velt); under load the role's waiter woke for its
//! sockets at nearly every request and woke another worker each time. The monitor wakes one when
//! the time comes near with no worker waiting for it, so a timer's time comes while the only awake
//! worker runs a long poll.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use no_window::command;

mod no_window;
mod runtime_support;
mod std_unix;
mod test_dir;

#[cfg(unix)]
#[test]
fn sched_order_wait_white_box_tests_pass() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    std_unix::velt_test_in_std_copy(
        "lang/hooks/sched_order_wait.test.velt",
        include_str!("std_unix/lang/hooks/sched_order_wait.test.velt"),
    );
}

/// A module the program below imports from a copy of std (`velt/zz_probe`): programs may not
/// import the executor's own modules.
const PROBE: &str = r#"
import * as m from "velt/lang/hooks/sched_mem";
import * as l from "velt/lang/hooks/sched_order_list";
import * as t from "velt/lang/hooks/sched_task";

/** Does worker `i` wait for the time of Node's timer order (`O_WAITER`)? */
export function waitsForTimers(i: usize): bool {
  const b = l.order();
  return b !== 0 && m.load(b + l.O_WAITER) === t.worker(i);
}

/** Does worker `i` sleep (its park word at 1) without waiting for the order's time? */
export function sleepsWithoutTime(i: usize): bool {
  return m.load32(t.worker(i) + t.E_PARK) === 1 && !waitsForTimers(i);
}
"#;

const LONG_POLL: &str = r#"
import { sleepsWithoutTime, waitsForTimers } from "velt/zz_probe";

const FIRED = new Atomic<i64>(0);
const SEEN = new Atomic<i64>(0);

/** Sleeps in steps until worker 0 saw it wait for the timer and sleeps without the time; spins. */
async function busyAfterSleep(): Promise<number> {
  let steps = 0;
  while (true) {
    await sleep(10);
    if (SEEN.load() === 1 && sleepsWithoutTime(0)) {
      break;
    }
    steps++;
    if (steps === 1000) {
      return -1;
    }
  }
  const s = Date.now();
  while (FIRED.load() === 0 && Date.now() - s < 2000) {}
  return Date.now() - s;
}

/** Keeps worker 0 running until worker 1 waits for the timer (10 s at most: a watchdog). */
async function untilWorker1Waits(): Promise<bool> {
  const s = Date.now();
  while (!waitsForTimers(1) && Date.now() - s < 10000) {}
  if (!waitsForTimers(1)) {
    return false;
  }
  SEEN.store(1);
  return true;
}

async function main() {
  setTimeout(() => {
    FIRED.store(1);
  }, 250);
  const busy = spawn(busyAfterSleep(), { worker: 1 });
  const waits = await spawn(untilWorker1Waits(), { worker: 0 });
  if (!waits) {
    console.log("worker 1 never waited for the timer");
    return;
  }
  const took = await busy;
  if (took < 0) {
    console.log("worker 0 never slept without the time");
  } else {
    console.log(took < 1000 ? "fired during the spin" : `late: ${took} ms`);
  }
}
"#;

/// Copies directory `from` into `to`.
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

/// Two workers. `main` sets a timer of 250 ms (its callback runs in `main`'s task, homed on worker
/// 0) and a task pinned to worker 1 sleeps in steps of 10 ms, then spins until the timer fired (2 s
/// at most). Worker 1 parks for each step and becomes the worker that waits for Node's timers;
/// worker 0 runs a task until it reads worker 1 in that role in the order's block (whichever parks
/// first takes it, and on some machines worker 0 parked first, waited for the time itself, and the
/// case below never came), then parks, so it sleeps with no time. Worker 1 leaves its steps only at
/// a wake that finds worker 0 so (its park word up, not the waiter): no step depends on how soon a
/// thread runs (a fixed 50 ms sleep missed worker 0's look on a loaded CI runner). Then worker 1
/// has given the role up and spins: with the time far off it wakes nobody to take the role, and
/// only the monitor's look, once the time is near, wakes worker 0 to wait for it
/// (sched_order_wait.velt `watch`). Without the look the timer fires only after the spin gave up.
/// Five runs.
#[test]
fn a_timer_comes_while_the_only_awake_worker_runs_a_long_poll() {
    if !cfg!(any(unix, windows)) {
        return;
    }
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    let std_dir = dir.path().join("std");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std_dir,
    );
    std::fs::create_dir_all(std_dir.join("zz_probe")).unwrap();
    std::fs::write(std_dir.join("zz_probe/index.velt"), PROBE).unwrap();
    let file = dir.path().join("long_poll.velt");
    std::fs::write(&file, LONG_POLL).unwrap();
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let exe = dir.path().join(format!("long_poll{suffix}"));
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .env("VELT_SCHEDULER", "std")
        .env("VELT_STD", &std_dir)
        .env("VELT_HOME", dir.path().join("home"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    for run in 0..5 {
        let mut child = command(&exe)
            .env("VELT_THREADS", "2")
            .env_remove("VELT_SCHEDULER")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A watchdog, not a synchronization: a timer that never fires would hang the test run.
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(60) {
                child.kill().unwrap();
                panic!("run {run}: still running after a minute");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let o = child.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "run {run}: {out}{stderr}");
        assert_eq!(out, "fired during the spin\n", "run {run}");
    }
}
