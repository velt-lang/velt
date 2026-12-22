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
mod std_unix;
mod test_dir;

#[cfg(unix)]
#[test]
fn sched_order_wait_white_box_tests_pass() {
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

/** Does worker `i` sleep (its park word at 1) while no worker waits for the order's time? */
export function sleepsAndNobodyWaits(i: usize): bool {
  const b = l.order();
  return m.load32(t.worker(i) + t.E_PARK) === 1 && b !== 0 && m.load(b + l.O_WAITER) === 0;
}
"#;

/// Prints "fired" or "late" ([`a_timer_comes_while_the_only_awake_worker_runs_a_long_poll`]), or that
/// the case didn't come in 30 s, which fails the test too.
const LONG_POLL: &str = r#"
import { sleepsAndNobodyWaits, waitsForTimers } from "velt/zz_probe";

const FIRED = new Atomic<i64>(0);

/**
 * When the timer is due, and when worker 1 stops waiting for it (ms after it was set). Worker 0
 * also wakes by itself, a second after it last gave memory back or first slept without a time
 * (sched_trim.velt), and would then fire a timer that is due: for the first timer that is after
 * `LATE`. For a later one it may fall between the two, and that run says "fired" either way.
 */
const DUE = 600;
const LATE = 900;
/**
 * Worker 1 was off its core for longer than this (ms): the whole process may have stood still past
 * `LATE`, and worker 1 be the first to run again, so nothing is judged.
 */
const PAUSE = 50;

/** Keeps worker 0 running until worker 1 waits for the timer: true, or false after 100 ms. */
async function untilWorker1Waits(): Promise<bool> {
  const s = Date.now();
  while (Date.now() - s < 100) {
    if (waitsForTimers(1)) {
      return true;
    }
  }
  return false;
}

/**
 * On worker 1, the timer set at `set`: worker 1 parks and takes the role while worker 0 runs, then
 * worker 0 parks without it; worker 1 wakes, gives the role up and stays in this poll. "fired" or
 * "late", or "again" when worker 0 took the role as it parked or woke for something else, or on a `PAUSE`.
 */
async function longPoll(set: number): Promise<string> {
  if (!(await spawn(untilWorker1Waits(), { worker: 0 }))) {
    return "again";
  }
  await sleep(10);
  // One poll from here on. Worker 0 is on its way to sleep, or took the role as it went.
  const s = Date.now();
  while (!sleepsAndNobodyWaits(0)) {
    if (Date.now() - s > 5) {
      return "again";
    }
  }
  let last = Date.now();
  while (last - set < LATE && (last - set < DUE - 10 || FIRED.load() === 0)) {
    if (last - set < DUE - 10 && !sleepsAndNobodyWaits(0)) {
      return "again";
    }
    const now = Date.now();
    if (now - last > PAUSE) {
      return "again";
    }
    last = now;
  }
  return FIRED.load() === 1 ? "fired" : "late";
}

async function main() {
  const start = Date.now();
  while (Date.now() - start < 30000) {
    FIRED.store(0);
    const timer = setTimeout(() => {
      FIRED.store(1);
    }, DUE);
    const set = Date.now();
    while (Date.now() - set < DUE - 200) {
      const r = await spawn(longPoll(set), { worker: 1 });
      if (r !== "again") {
        console.log(r);
        return;
      }
    }
    clearTimeout(timer);
  }
  console.log("the case never came");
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

/// Two workers, the timer's callback in `main`'s task, homed on worker 0. The case: the timer waits,
/// worker 0 sleeps, no worker waits for the timer's time, and worker 1, the only one awake, stays in
/// one poll past that time. Then only the monitor's look, once the time is near, wakes worker 0 for
/// it (sched_order_wait.velt `watch`); without the look the timer fires after the poll.
///
/// Which worker takes the role as both park is a race, and worker 0 kept it once it had it, however
/// long the program then waited: so the program looks at the roles, before and during the long poll,
/// and sets the case up again until it has it. No step depends on how soon a thread runs, but for
/// the timer's callback, which has 300 ms.
#[test]
fn a_timer_comes_while_the_only_awake_worker_runs_a_long_poll() {
    if !cfg!(any(unix, windows)) {
        return;
    }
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
        .env("VELT_STD", &std_dir)
        .env("VELT_HOME", dir.path().join("home"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    for run in 0..3 {
        let mut child = command(&exe)
            .env("VELT_THREADS", "2")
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
        assert_eq!(
            out, "fired\n",
            "run {run} (the scheduler was not tested if the case never came)"
        );
    }
}
