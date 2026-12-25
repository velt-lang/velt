//! Gather-back (#3097, std/lang/hooks/sched_gather.velt): tasks a burst spread over the workers
//! come back to worker 0 once the load is gone. Actors anchored to their worker (each slept once),
//! which worker 0's saturated queue offered to idle workers during a burst, then answer low-rate
//! calls from a caller pinned to worker 0, each call reaching them through their worker's inbox
//! and waking it: by the last round every actor answers on worker 0. (An actor that may move
//! runs in its caller's slot and never passes the inbox: with those, and a caller the burst may
//! move too, the last round only showed where the caller was.) Across the runs some actor did
//! spread (else the test shows nothing), and the blocks balance.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use no_window::command;
use sched_workers_support::has_threads;

mod no_window;
mod rc_stats;
mod sched_workers_support;
mod test_dir;

const PROGRAM: &str = r#"import { currentWorker } from "velt/task";
import { channel, Channel } from "velt/sync";

class Gate {
  stop: Atomic<i64> = new Atomic<i64>(0);
}

async function busy(gate: shared<Gate>): Promise<void> {
  while (gate.stop.load() == 0) {
    let x = 0;
    for (let i = 0; i < 20000; i++) {
      x += i % 7;
    }
    if (x < 0) {
      console.log("never");
    }
    await yieldNow();
  }
}

// Answers each call with the worker it runs on, after a little work (a burst's call queues it
// among the busy tasks for a while). It slept once, so it is anchored to its worker: a call from
// another worker reaches it through its worker's inbox (a task that may move runs in its
// caller's slot instead, and never meets the gather-back).
async function actor(calls: Channel<i64>, answers: Channel<i64>): Promise<void> {
  await sleep(1);
  while (true) {
    const v = await calls.receive();
    if (v === null) {
      break;
    }
    // In parts, yielding between them: the actor waits in its worker's queue, which an offer
    // takes from, as a task with work to do.
    let x = 0;
    for (let part = 0; part < 4; part++) {
      for (let i = 0; i < 2000; i++) {
        x += (i + v) % 5;
      }
      await yieldNow();
    }
    await answers.send(x < 0 ? -1 : currentWorker());
  }
}

const ACTORS = 16;
const BURSTS = 50;

// The caller, pinned to worker 0: the burst can't move it, so an actor away from worker 0 is
// away from its caller.
async function caller(): Promise<void> {
  const calls: Channel<i64>[] = [];
  const answers: Channel<i64>[] = [];
  const actors: Promise<void>[] = [];
  for (let a = 0; a < ACTORS; a++) {
    calls.push(channel<i64>(1));
    answers.push(channel<i64>(1));
    actors.push(spawn(actor(calls[a], answers[a])));
  }
  // Bursts until one spread actors. In a burst worker 0's queue waits long, so it offers tasks,
  // actors among them, but only to a worker that sleeps: when the busy tasks settle on every
  // worker first, that burst moves no actor however long it goes on, so it ends and the next
  // begins with the workers asleep again.
  let spread = 0;
  for (let burst = 0; burst < BURSTS && spread == 0; burst++) {
    const gate = shared(new Gate());
    const busyOnes: Promise<void>[] = [];
    for (let i = 0; i < 8; i++) {
      busyOnes.push(spawn(busy(gate)));
    }
    // Every actor called at once, then the answers: all of them queue with the busy tasks (an
    // offer takes a window or two).
    for (let r = 0; r < 40; r++) {
      spread = 0;
      for (let a = 0; a < ACTORS; a++) {
        await calls[a].send(r);
      }
      for (let a = 0; a < ACTORS; a++) {
        if ((await answers[a].receive()) != 0) {
          spread++;
        }
      }
    }
    gate.stop.store(1);
    await Promise.all(busyOnes);
    await sleep(5);
  }
  // Low rate: a call per actor, then a pause in which their workers go back to sleep.
  let away = 0;
  for (let r = 0; r < 80; r++) {
    away = 0;
    for (let a = 0; a < ACTORS; a++) {
      await calls[a].send(r);
      if ((await answers[a].receive()) != 0) {
        away++;
      }
    }
    await sleep(1);
  }
  for (let a = 0; a < ACTORS; a++) {
    calls[a].close();
  }
  await Promise.all(actors);
  console.log(`spread ${spread > 0}`);
  console.log(`away at the end ${away}`);
}

async function main() {
  await spawn(caller(), { worker: 0 });
}
"#;

/// Runs `exe` with `env`, killed after a minute: its exit code (`None` when killed) and output.
fn run(exe: &Path, env: &[(&str, &str)]) -> (Option<i32>, String) {
    let mut child = command(exe)
        .env_remove("VELT_RESCUE")
        .env("VELT_RC_STATS", "1")
        .env("VELT_DEBUG_ALLOC", "1")
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code();
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        // timing: polls the child for its exit under a one-minute cap, assumes no timing
        std::thread::sleep(Duration::from_millis(20));
    };
    let o = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (code, text)
}

/// Whether the `rc stats:` line shows as many blocks and heap strings freed as allocated
/// (`rc_stats::balance`).
fn balanced(out: &str) -> bool {
    out.lines()
        .find(|l| l.starts_with("rc stats:"))
        .and_then(rc_stats::balance)
        .is_some_and(|(a, f)| a == f)
}

#[test]
fn actors_a_burst_spread_come_back_to_worker_0() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("gather.velt");
    std::fs::write(&file, PROGRAM).unwrap();
    let exe = dir
        .path()
        .join(format!("gather{}", if cfg!(windows) { ".exe" } else { "" }));
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut spread = 0;
    for _ in 0..6 {
        let (code, out) = run(&exe, &[("VELT_THREADS", "4")]);
        assert_eq!(code, Some(0), "{out}");
        assert!(balanced(&out), "blocks not balanced: {out}");
        if out.contains("spread true") {
            spread += 1;
            assert!(
                out.contains("away at the end 0\n"),
                "spread actors stayed away: {out}"
            );
        }
    }
    assert!(spread > 0, "no actor spread in any run");
}

/// A fan-out (spectral-norm's main_mt shape, #4090): every round spawns blocks of work that may
/// move, from worker 0, and joins them. Each block reaches an idle worker's inbox alone, so after
/// 16 such takes (a few rounds) the worker counts as idle; gather-back must leave such tasks where
/// they are (only anchored ones go back), or worker 0 runs most later rounds' blocks itself. The
/// decision itself is tested in std/lang/hooks/sched_gather.test.velt.
const FAN_OUT: &str = r#"import { currentWorker } from "velt/task";

async function block(round: i64, i: i64): Promise<i64> {
  let x = 0;
  for (let j = 0; j < 200000; j++) {
    x += (j + round + i) % 7;
  }
  return x < 0 ? -1 : currentWorker();
}

const ROUNDS = 60;
const BLOCKS = 8;

async function main() {
  let away = 0;
  for (let r = 0; r < ROUNDS; r++) {
    const tasks: Promise<i64>[] = [];
    for (let i = 0; i < BLOCKS; i++) {
      tasks.push(spawn(block(r, i)));
    }
    const workers = await Promise.all(tasks);
    // The last 20 rounds come after any run of idle takes could gather the blocks.
    if (r >= ROUNDS - 20) {
      for (const w of workers) {
        if (w != 0) {
          away++;
        }
      }
    }
  }
  console.log(`away ${away}`);
}
"#;

#[test]
fn a_fan_out_runs_and_reports_its_spread() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("fan_out.velt");
    std::fs::write(&file, FAN_OUT).unwrap();
    let exe = dir.path().join(format!(
        "fan_out{}",
        if cfg!(windows) { ".exe" } else { "" }
    ));
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // 160 blocks in the last 20 rounds, 3 of 4 workers away from worker 0. How many run away
    // depends on how the OS runs the worker threads: on a quiet 4-core machine 82-140 whether or
    // not gather-back may hand them back, and on a loaded CI runner as few as 2 (the blocks
    // spawned on worker 0 run there when the other workers don't get the CPU). So the count is
    // printed, not checked; std/lang/hooks/sched_gather.test.velt checks gather-back's decision.
    let mut seen = Vec::new();
    for _ in 0..6 {
        let (code, out) = run(&exe, &[("VELT_THREADS", "4")]);
        assert_eq!(code, Some(0), "{out}");
        assert!(balanced(&out), "blocks not balanced: {out}");
        let away: u32 = out
            .lines()
            .find_map(|l| l.strip_prefix("away "))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or_else(|| panic!("no away line: {out}"));
        seen.push(away);
    }
    eprintln!("fan-out blocks away from worker 0: {seen:?} of 160");
}
