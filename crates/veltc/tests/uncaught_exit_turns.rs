//! An uncaught rejection's report ends the program before the next timer's or immediate's
//! callback runs (#4854): as the golden `std/promise_in_state_immediates`, the program leaves a
//! rejection in module state in one immediate, and the second immediate, which would claim it,
//! must not run once the report began. The decision that reports takes the entry off the
//! executor's list, then hands the exit to worker 0; a decision on another worker that found the
//! list empty meanwhile woke the held turn, which ran its callback before the exit
//! (std/lang/hooks/sched_node_handed.velt `pending`). That needed two workers deciding at once
//! and the reporting one preempted right there (one run in 25 printed `second` on Windows, one in
//! 250 on Linux). Here the window is held open (`VELT_SCHED_HANDLE_PAUSE=deciding`, which only a
//! counted run reads, sched_debug.velt): worker 0, which runs `main`'s turns, leaves the decision
//! to the worker of a task that sleeps in a loop, and the held turns are offered their wake while
//! it decides. Every run printed `second` before the fix.

use std::path::{Path, PathBuf};

use no_window::command;

mod no_window;
mod test_dir;

/// Runs per worker count, each with the window held open.
const RUNS: u32 = 8;

/// Workers only start where `#sched-thread` has threads (macOS, Linux and Windows).
fn has_threads() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

fn build(dir: &Path, src: &str) -> PathBuf {
    let file = dir.join("prog.velt");
    std::fs::write(&file, src).unwrap();
    let exe = dir.join(if cfg!(windows) { "prog.exe" } else { "prog" });
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    exe
}

#[test]
fn no_callback_runs_after_the_uncaught_report() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), PROGRAM);
    let mut wrong = vec![];
    for threads in ["4", "8"] {
        for run in 0..RUNS {
            let out = command(&exe)
                .env("VELT_THREADS", threads)
                .env("VELT_RC_STATS", "1")
                .env("VELT_SCHED_HANDLE_PAUSE", "deciding")
                .env_remove("VELT_RESCUE")
                .env_remove("VELT_SCHEDULER")
                .output()
                .unwrap();
            let got = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
            if got != "throwing k0\n" || out.status.code() != Some(1) {
                wrong.push(format!(
                    "{threads} workers, run {run}: exit {:?}, stdout {got:?}",
                    out.status.code()
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} runs went on after the report:\n{}",
        wrong.len(),
        2 * RUNS,
        wrong.join("\n")
    );
}

/// tests/golden/std/promise_in_state_immediates.velt with a task on worker 1 that sleeps in a
/// loop: its worker comes to a boundary every few milliseconds and decides there. Node prints
/// `throwing k0`, then reports the rejection and exits with 1.
const PROGRAM: &str = r#"class Boom extends Error {}

const byName = new Map<string, Promise<number>>();

async function rejNow(w: string): Promise<number> throws Boom {
  console.log("throwing", w);
  throw new Boom(w);
}

async function claim(): Promise<void> {
  const q = byName.get("k0");
  byName.delete("k0");
  if (q !== undefined) {
    try {
      await q;
    } catch (e) {
      console.log("caught");
    }
  }
}

async function ticker(): Promise<void> {
  for (let i = 0; i < 1000; i++) {
    await sleep(2);
  }
}

async function main(): Promise<void> {
  void spawn(ticker(), { worker: 1 });
  setImmediate(async () => {
    byName.set("k0", rejNow("k0"));
  });
  setImmediate(async () => {
    console.log("second");
    await claim();
  });
  await sleep(20);
  console.log("done");
}

await main();
"#;
