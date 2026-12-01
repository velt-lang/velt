//! What a poll printed before it woke a task comes out before what the woken task prints, when a
//! rescue moves that task to another worker while the poll still runs (#4184; a wake on a shared
//! worker publishes first, std/lang/hooks/sched_wake.velt `schedule`).

use sched_workers_support::{build_and_run_with, has_threads, manifest};

mod no_window;
mod runtime_support;
mod sched_workers_support;
mod test_dir;

/// How often each program runs per worker count.
const RUNS: usize = 5;

/// `main` prints, then wakes three tasks in the poll a rescue of a lazy worker 0 (1 worker) made
/// shared: the first goes to worker 0's slot, the others to its queue, which the rescue takes
/// from. It then spins until one of them, moved, ran a poll past its line, so the line is out.
#[test]
fn lines_printed_before_wakes_come_first_when_a_rescue_moves_the_woken_tasks() {
    moved_wakes(3, "1");
}

/// [`lines_printed_before_wakes_come_first_when_a_rescue_moves_the_woken_tasks`] on workers shared
/// from the start.
#[test]
fn lines_printed_before_wakes_come_first_on_several_workers() {
    moved_wakes(3, "4");
    moved_wakes(3, "8");
}

/// One woken task, in the slot of a shared worker: a rescue of the stalled worker takes that too.
/// (The rescue of a lazy worker 0 leaves the slot alone.)
#[test]
fn a_line_printed_before_one_wake_comes_first_on_several_workers() {
    moved_wakes(1, "4");
    moved_wakes(1, "8");
}

/// The printing poll runs on another worker than the home of the tasks it wakes: they go to that
/// worker's slot and queue, where its rescue takes them.
#[test]
fn a_line_printed_on_another_worker_before_wakes_comes_first() {
    runs_in_order(WOKEN_AWAY, 1, "4");
    runs_in_order(WOKEN_AWAY, 3, "4");
    runs_in_order(WOKEN_AWAY, 3, "8");
}

/// Runs [`WOKEN`] with `wakes` waiting tasks and `threads` workers.
fn moved_wakes(wakes: usize, threads: &str) {
    runs_in_order(WOKEN, wakes, threads);
}

/// Runs `program` with `wakes` waiting tasks and `threads` workers: each prints `main line` before
/// what any woken task prints.
fn runs_in_order(program: &str, wakes: usize, threads: &str) {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let src = format!("{program}{UNTIL}").replace("$WAKES", &wakes.to_string());
    let woken: Vec<String> = (0..wakes).map(|i| format!("woke {i}")).collect();
    // Built (and run once); the checked runs below.
    let env = [("VELT_RESCUE", "1"), ("VELT_RT_DEBUG_ALLOC", "1")];
    build_and_run_with(dir.path(), "woken", &src, threads, &env);
    let exe = if cfg!(windows) {
        "woken_std.exe"
    } else {
        "woken_std"
    };
    for run in 0..RUNS {
        let o = no_window::command(dir.path().join(exe))
            .env("VELT_THREADS", threads)
            .envs(env)
            .output()
            .unwrap();
        let out = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        let code = o.status.code().unwrap_or(-1);
        let mut lines: Vec<&str> = out.lines().collect();
        // Moved tasks run on any worker: their own lines come in any order.
        let end = lines.len().saturating_sub(1);
        if let Some(moved) = lines.get_mut(2..end) {
            moved.sort_unstable();
        }
        let mut want = vec!["main start", "main line"];
        want.extend(woken.iter().map(String::as_str));
        want.push("main done");
        assert_eq!(
            (code, lines),
            (0, want),
            "run {run}, {threads} workers, {wakes} wakes; printed:\n{out}"
        );
    }
}

/// The programs' spins: bounded, so a rescue that moves nothing fails the test with a line saying
/// what it waited for, where it would hang.
const UNTIL: &str = r#"
function until(what: string, ready: () => bool): void {
  // timing: a 10 s bound on what takes milliseconds; it only ends the broken case.
  const end = Date.now() + 10000;
  while (!ready()) {
    if (Date.now() > end) {
      console.log(`gave up waiting for ${what}`);
      process.exit(1);
    }
  }
}
"#;

const WOKEN: &str = r#"const RUNS_AWAY = new Atomic<i64>(0);
const MOVED = new Atomic<i64>(0);

async function filler(): Promise<void> {
  RUNS_AWAY.store(1);
}

async function waiter(i: i64, p: Promise<void>): Promise<void> {
  await p;
  console.log(`woke ${i}`);
  // A poll later, so that line is published (its poll's end) when `main` reads this.
  await yieldNow();
  MOVED.store(1);
}

async function main() {
  const resolves: (() => void)[] = [];
  const tasks: Promise<void>[] = [];
  for (let i: i64 = 0; i < $WAKES; i++) {
    const { promise, resolve } = Promise.withResolvers<void>();
    resolves.push(() => resolve());
    tasks.push(spawn(waiter(i, promise)));
  }
  await yieldNow();
  console.log("main start");
  for (let i = 0; i < 4; i++) {
    tasks.push(spawn(filler()));
  }
  // A filler runs on another worker: this worker is shared now, and this poll still runs.
  until("a filler on another worker", () => RUNS_AWAY.load() !== 0);
  console.log("main line");
  for (const r of resolves) {
    r();
  }
  // Only a rescue, or another worker, runs a woken task while this poll spins.
  until("a woken task on another worker", () => MOVED.load() !== 0);
  for (const t of tasks) {
    await t;
  }
  console.log("main done");
}
"#;

/// [`WOKEN`] with the poll that prints and wakes in a task of its own: `main` holds worker 0, the
/// home of the waiting tasks, until it is done, so it runs on another worker.
const WOKEN_AWAY: &str = r#"import { channel, Channel } from "velt/sync";

const DONE = new Atomic<i64>(0);
const MOVED = new Atomic<i64>(0);

async function waiter(i: i64, out: Channel<() => void>): Promise<void> {
  const { promise, resolve } = Promise.withResolvers<void>();
  out.trySend(() => resolve());
  await promise;
  console.log(`woke ${i}`);
  // A poll later, so that line is published (its poll's end) when the waker reads this.
  await yieldNow();
  MOVED.store(1);
}

async function waker(made: Channel<() => void>): Promise<void> {
  const resolves: (() => void)[] = [];
  for (let i = 0; i < $WAKES; i++) {
    const r = await made.receive();
    if (r != null) {
      resolves.push(r);
    }
  }
  console.log("main line");
  for (const r of resolves) {
    r();
  }
  // Only a rescue, or another worker, runs a woken task while this poll spins.
  until("a woken task on another worker", () => MOVED.load() !== 0);
  DONE.store(1);
}

async function main() {
  const made = channel<() => void>($WAKES);
  const tasks: Promise<void>[] = [];
  for (let i: i64 = 0; i < $WAKES; i++) {
    tasks.push(spawn(waiter(i, made)));
  }
  await yieldNow();
  console.log("main start");
  tasks.push(spawn(waker(made)));
  until("the waker's end", () => DONE.load() !== 0);
  for (const t of tasks) {
    await t;
  }
  console.log("main done");
}
"#;
