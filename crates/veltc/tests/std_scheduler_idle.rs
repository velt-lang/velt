//! What an idle worker of the executor in Velt does with other workers about (#4521): its spin's
//! budget grows only when a spin or a short park ended with a task from another thread (not at a
//! wake that brought nothing, nor at its own sockets), it leaves worker 0 asleep while another
//! worker is awake or a wait is linked, and a worker that runs tasks wakes a sleeping one to wait
//! for Node's timers only once their time is near (white-box:
//! std_unix/lang/hooks/sched_idle.test.velt). The monitor wakes one when the time comes near with
//! no worker waiting for it, so a timer's time comes while the only awake worker runs a long poll.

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
fn sched_idle_white_box_tests_pass() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    std_unix::velt_test_in_std_copy(
        "lang/hooks/sched_idle.test.velt",
        include_str!("std_unix/lang/hooks/sched_idle.test.velt"),
    );
}

/// Two workers. `main`'s timer of 200 ms wakes sleeping worker 1, which parks again as the worker
/// that waits for Node's timers. A task pinned there sleeps 20 ms meanwhile while `main` waits for
/// it, so worker 0 sleeps with no time. At 20 ms worker 1 wakes for that sleep, gives the role up
/// and runs the task, which spins until the timer fired (2 s at most): with the time 180 ms off,
/// it wakes nobody to take the role, and only the monitor's look, once the time is near, wakes
/// worker 0 to wait for it (sched_order_wait.velt `watch`). Without it the timer fired only after
/// the spin gave up (5 runs in 5). Five runs.
#[test]
fn a_timer_comes_while_the_only_awake_worker_runs_a_long_poll() {
    if !cfg!(any(unix, windows)) {
        return;
    }
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    let src = "const FIRED = new Atomic<i64>(0);

async function busyAfterSleep(): Promise<number> {
  await sleep(20);
  const s = Date.now();
  while (FIRED.load() === 0 && Date.now() - s < 2000) {}
  return Date.now() - s;
}

async function main() {
  setTimeout(() => {
    FIRED.store(1);
  }, 200);
  const took = await spawn(busyAfterSleep(), { worker: 1 });
  console.log(took < 1000 ? \"fired during the spin\" : `late: ${took} ms`);
}
";
    let file = dir.path().join("long_poll.velt");
    std::fs::write(&file, src).unwrap();
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let exe = dir.path().join(format!("long_poll{suffix}"));
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .env("VELT_SCHEDULER", "std")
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
