//! Workers that start on demand (std/lang/hooks/sched_workers.velt `startNext`, #5224): an idle
//! program with several workers configured runs worker 0 and the monitor only; a task pinned to
//! a worker starts it (and those before it); tasks that compute behind each other start helpers.
//! Linux only: the program counts its threads in `/proc/self/status`.
#![cfg(target_os = "linux")]

mod no_window;
mod sched_workers_support;
mod test_dir;

use sched_workers_support::{build_and_run, has_threads};

const PROGRAM: &str = r#"import { readFileSync } from "velt/fs";
import { workerCount, currentWorker } from "velt/task";

function threads(): string {
  for (const line of readFileSync("/proc/self/status").split("\n")) {
    if (line.startsWith("Threads:")) {
      return line.substring(8).trim();
    }
  }
  return "?";
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function busy(): Promise<i64> {
  const until = Date.now() + 150;
  let x = 0;
  while (Date.now() < until) {
    x++;
  }
  return currentWorker();
}

async function main() {
  await sleep(50);
  console.log(`idle: workers ${workerCount()}, threads ${threads()}`);
  const at = await spawn((async () => currentWorker())(), { worker: 5 });
  console.log(`pinned to 5 ran on ${at}, threads ${threads()}`);
  const tasks: Promise<i64>[] = [];
  for (let i = 0; i < 6; i++) {
    tasks.push(spawn(busy()));
  }
  const seen = new Set<i64>();
  for (const t of tasks) {
    seen.add(await t);
  }
  console.log(`computing tasks spread: ${seen.size > 1}`);
}
"#;

#[test]
fn workers_start_when_work_needs_them() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let (code, out) = build_and_run(dir.path(), "on_demand", PROGRAM, "8");
    assert_eq!(
        (code, out.as_str()),
        (
            0,
            // Idle: worker 0 and the monitor. Pinned to worker 5: workers 0-5 and the monitor.
            "idle: workers 8, threads 2\npinned to 5 ran on 5, threads 7\ncomputing tasks spread: true\n"
        ),
        "on_demand"
    );
}

const PINS_UNDER_A_LIMIT: &str = r#"import { workerCount, currentWorker } from "velt/task";

async function main() {
  const n = workerCount();
  let ran = 0;
  let here = 0;
  for (let w = 0; w < n; w++) {
    const at = await spawn((async () => currentWorker())(), { worker: w });
    ran++;
    if (at == w) here++;
  }
  console.log(`ran ${ran} of ${n}, ${here} where pinned, workers now ${workerCount()}`);
}
"#;

/// A worker whose thread cannot start (a process limit; `VELT_DEBUG_WORKER_STARTS` makes the
/// third start fail): the workers that run are the count from then on, and a task pinned to a
/// configured worker past them runs on one that does, as an HTTP server's accept loops pinned
/// over `workerCount()` need.
#[test]
fn pins_past_a_worker_that_cannot_start_run_on_the_others() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let (code, out) = sched_workers_support::build_and_run_with(
        dir.path(),
        "pins_limit",
        PINS_UNDER_A_LIMIT,
        "8",
        &[("VELT_DEBUG_WORKER_STARTS", "2")],
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "ran 8 of 8, 3 where pinned, workers now 3\n"),
        "pins_limit"
    );
}

const PINS_DURING_A_START: &str = r#"import { workerCount, currentWorker } from "velt/task";

function burn(ms: number): void {
  const until = performance.now() + ms;
  while (performance.now() < until) {}
}

async function busy(): Promise<number> {
  burn(20);
  return 1;
}

async function main() {
  const n = workerCount();
  const tasks: Promise<number>[] = [];
  for (let i = 0; i < 4; i++) tasks.push(spawn(busy()));
  // The monitor starts a worker for them, and is held in that start.
  burn(15);
  // Before its thread is asked for, and once it runs and has parked.
  const early: Promise<i64>[] = [];
  for (let i = 0; i < 30; i++) {
    early.push(spawn((async () => currentWorker() as i64)(), { worker: 1 }));
    burn(5);
  }
  const pins: Promise<i64>[] = [];
  for (let w = 0; w < n; w++) {
    pins.push(spawn((async () => currentWorker() as i64)(), { worker: w }));
  }
  let first = 0;
  for (const p of early) {
    if ((await p) == 1) first++;
  }
  let here = 0;
  for (let w = 0; w < n; w++) {
    if ((await pins[w]) == w) here++;
  }
  let sum = 0;
  for (const t of tasks) sum += await t;
  console.log(`ran ${n} and ${sum}, ${first} on 1, ${here} where pinned, workers now ${workerCount()}`);
}
"#;

/// Tasks pinned while the monitor starts a worker, the start held open (`starting`): each runs on
/// its worker, or, when that start fails (`VELT_DEBUG_WORKER_STARTS`), on one that runs.
#[test]
fn pins_made_during_a_start_wait_for_it() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    for (starts, here) in [("", 8), ("0", 1), ("1", 2)] {
        let (code, out) = sched_workers_support::build_and_run_with(
            dir.path(),
            "pins_starting",
            PINS_DURING_A_START,
            "8",
            &[
                ("VELT_DEBUG_WORKER_STARTS", starts),
                ("VELT_RC_STATS", "1"),
                ("VELT_SCHED_HANDLE_PAUSE", "starting"),
            ],
        );
        // The counters, which the pause needs, print their own line after it.
        let line = out.lines().next().unwrap_or_default();
        let first = if here > 1 { 30 } else { 0 };
        let want = format!("ran 8 and 4, {first} on 1, {here} where pinned, workers now {here}");
        assert_eq!(
            (code, line),
            (0, want.as_str()),
            "worker starts allowed: `{starts}`"
        );
    }
}

const STALLED_UNDER_A_LIMIT: &str = r#"function burn(ms: number): void {
  const until = performance.now() + ms;
  while (performance.now() < until) {}
}

async function busy(): Promise<number> {
  burn(20);
  return 1;
}

async function main() {
  const tasks: Promise<number>[] = [];
  for (let i = 0; i < 12; i++) tasks.push(spawn(busy()));
  burn(20);
  let sum = 0;
  for (const t of tasks) sum += await t;
  console.log(`done ${sum}`);
}
"#;

/// Computing tasks when a worker's thread cannot start: the monitor moves them only to workers
/// that run. The limits refuse the first start, a later one, and a spare's (8 workers run).
#[test]
fn stalled_tasks_go_to_workers_that_run() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    for (threads, starts) in [("8", "0"), ("8", "2"), ("2", "1"), ("8", "7")] {
        let (code, out) = sched_workers_support::build_and_run_with(
            dir.path(),
            "stalled_limit",
            STALLED_UNDER_A_LIMIT,
            threads,
            &[("VELT_DEBUG_WORKER_STARTS", starts)],
        );
        assert_eq!(
            (code, out.as_str()),
            (0, "done 12\n"),
            "{threads} workers, starts allowed: {starts}"
        );
    }
}
