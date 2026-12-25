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

/**
 * Does worker `i` sleep (its park word at 1) while no worker waits for the time of Node's timer
 * order (`O_WAITER`)?
 */
export function sleepsAndNobodyWaits(i: usize): bool {
  const b = l.order();
  return m.load32(t.worker(i) + t.E_PARK) === 1 && b !== 0 && m.load(b + l.O_WAITER) === 0;
}
"#;

/// What the copy of std has changed, so that the case below comes by itself (file, text, new
/// text):
/// - worker 0 never waits for the order's time. Which worker takes that role as both park is a
///   race otherwise, and worker 0 kept it once it had it;
/// - no worker wakes by itself to give memory back, which would look at the timers too.
const STAGED: [(&str, &str, &str); 2] = [
    (
        "lang/hooks/sched_order_wait.velt",
        "  const was = m.cas(b + l.O_WAITER, 0, e);\n",
        "  if (e === t.worker(0)) {\n    return timeout;\n  }\n  const was = m.cas(b + l.O_WAITER, 0, e);\n",
    ),
    (
        "lang/hooks/sched_trim.velt",
        "  const cut = trim();\n",
        "  const cut: i64 = -1;\n",
    ),
];

/// Prints "fired" or "late" ([`a_timer_comes_while_the_only_awake_worker_runs_a_long_poll`]).
const LONG_POLL: &str = r#"
import { sleepsAndNobodyWaits } from "velt/zz_probe";

const FIRED = new Atomic<i64>(0);

/** Far longer than any pause of a machine (ms), and within the test's limit. */
const LATE = 30000;

/**
 * On worker 1, one poll: until worker 0 sleeps, then until the timer fires. "early" when it fired
 * before worker 0 slept.
 */
async function longPoll(): Promise<string> {
  while (!sleepsAndNobodyWaits(0)) {
    if (FIRED.load() === 1) {
      return "early";
    }
  }
  const s = Date.now();
  while (FIRED.load() === 0) {
    if (Date.now() - s > LATE) {
      return "late";
    }
  }
  return "fired";
}

async function main() {
  // A timer that fired before worker 0 slept is set again with twice the time.
  for (let due = 200; ; due *= 2) {
    FIRED.store(0);
    setTimeout(() => {
      FIRED.store(1);
    }, due);
    const r = await spawn(longPoll(), { worker: 1 });
    if (r !== "early") {
      console.log(r);
      return;
    }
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

/// Two workers, the timer's callback in `main`'s task, homed on worker 0. The case: the timer waits,
/// worker 0 sleeps, no worker waits for the timer's time, and worker 1, the only one awake, stays in
/// one poll past that time. Then only the monitor's look, once the time is near, wakes worker 0 for
/// it (sched_order_wait.velt `watch`); without the look the timer fires after the poll.
///
/// Nothing is left to chance or to a machine's speed (#5614): in this copy of std worker 0 takes no
/// role and does not wake by itself ([`STAGED`]), so it sleeps until the monitor wakes it, however
/// late a loaded machine lets either run, and the poll goes on until the timer has fired.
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
    for (file, text, new) in STAGED {
        let path = std_dir.join(file);
        let source = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(source.matches(text).count(), 1, "{file}: {text}");
        std::fs::write(&path, source.replace(text, new)).unwrap();
    }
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
        assert_eq!(out, "fired\n", "run {run}");
    }
}
