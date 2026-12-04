//! Started promises handed to another task in the executor in Velt (std/lang/hooks/sched_node.velt,
//! #2881, #2891): a promise made by `Promise.withResolvers` starts on the task that made it, and a
//! task it is passed to awaits or drops it, maybe on another worker while the first task finishes
//! it. The finish and the await meet only in the node's flags and awaiter word, which must be
//! claimed atomically, or the awaiting task is never woken. Each program runs several times at 2
//! workers with the checking allocator and the block count (`VELT_RT_DEBUG_ALLOC=1`,
//! `VELT_RC_STATS=1`): the result printed, every block freed.

use std::path::{Path, PathBuf};

use no_window::command;

mod no_window;
mod runtime_support;
mod std_unix;
mod test_dir;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Workers only start where `#sched-thread` has threads (macOS, Linux and Windows).
fn has_threads() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// The turn's work of handed-over rejections, white-box
/// (std_unix/lang/hooks/sched_turn_moves.test.velt, #4147): on worker blocks and tasks built by
/// hand, every move of tasks between workers (borrow, steal, the monitor's hand-over, a retired
/// spare's hand-on, a gather) leaves no task in transit and marks what it took from a worker that
/// had not acknowledged the flip; a run begun as a new turn at an earlier flip is old; a push
/// after a missed flip flips again; a wake of a task running, queued or yielded marks it. It
/// imports the scheduler's modules, which only link on macOS and Linux.
#[cfg(unix)]
#[test]
fn the_turns_work_white_box_tests_pass() {
    runtime_support::build_native_runtime(manifest());
    std_unix::velt_test_in_std_copy(
        "lang/hooks/sched_turn_moves.test.velt",
        include_str!("std_unix/lang/hooks/sched_turn_moves.test.velt"),
    );
}

/// `src` built with `VELT_SCHEDULER=std` in `dir`: the executable.
fn build_std(dir: &Path, name: &str, src: &str) -> PathBuf {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let exe = dir.join(format!(
        "{name}_std{}",
        if cfg!(windows) { ".exe" } else { "" }
    ));
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir)
        .env("VELT_SCHEDULER", "std")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    exe
}

/// Runs `exe` with `threads` workers (the default rescue), the checking allocator and the block
/// count: its exit code, stdout and stderr.
fn run(exe: &Path, threads: &str) -> (i32, String, String) {
    let o = command(exe)
        .env("VELT_THREADS", threads)
        .env("VELT_RT_DEBUG_ALLOC", "1")
        .env("VELT_RC_STATS", "1")
        .env_remove("VELT_RESCUE")
        .env_remove("VELT_SCHEDULER")
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

/// Every block allocated was freed (`VELT_RC_STATS`'s `blocks=allocated/freed`).
fn all_freed(err: &str) -> bool {
    err.split_whitespace()
        .find_map(|w| w.strip_prefix("blocks="))
        .and_then(|b| b.split_once('/'))
        .is_some_and(|(a, f)| a == f)
}

/// Runs of [`RESOLVES`]: on `main` before the fix, from 1 run in 3 (a loaded arm64 Mac) to 9 in
/// 10 (x86 Linux) lost the wake at 2 workers; 20 runs leave a broken std about a 0.1% chance to
/// pass them all on the slower of those.
const RUNS: usize = 20;

/// A round's poll opens 100k latches, among them the first and second promise of 1000 waiter
/// tasks, and spins until a task spawned behind it ran: at 2 workers the stall rescue hands that
/// task over, and the waiters, woken by the poll's microtasks finishing their first promise, run
/// on the other worker and await their second promise while the poll's task finishes it. Before
/// the fix, a waiter could read the node's flags before the finish set FINISHED and store its
/// waker after the finish found the awaiter word empty: never woken, so `Promise.all` and `main`
/// waited for ever, and the program ended through the end scan with exit code 0, no output and
/// about 14,000 blocks unfreed (#2891).
#[test]
fn a_waiter_awaiting_a_promise_finished_on_another_worker_is_woken() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "resolves", RESOLVES);
    let mut bad = Vec::new();
    for i in 0..RUNS {
        let (code, out, err) = run(&exe, "2");
        if code != 0 || out != "waited 9990000, marked 10\n" || !all_freed(&err) {
            bad.push(format!(
                "run {i}: exit {code}, stdout {out:?}, stderr {err}"
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {RUNS} runs went wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// Runs of [`DROPS`]: with `main`'s std before the fix, 15 of 30 runs (a loaded arm64 Mac) left
/// blocks unfreed; 12 runs leave a broken std about a 0.02% chance to pass them all.
const DROP_RUNS: usize = 12;

/// As [`a_waiter_awaiting_a_promise_finished_on_another_worker_is_woken`], but the waiters never
/// await their second promise: each drops it as it returns, while the poll's task finishes it on
/// the other worker (#2881's result drop). A started promise per waiter (`tick`) runs between the
/// finish of its two promises and spins until the waiter, woken by the first, is about to return,
/// so the drop and the finish meet. Before the fix the drop read the flags without FINISHED and
/// the finish read them without DETACHED: neither dropped the result (a block unfreed).
#[test]
fn a_promise_dropped_while_another_worker_finishes_it_drops_its_result_once() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "drops", DROPS);
    let mut bad = Vec::new();
    for i in 0..DROP_RUNS {
        let (code, out, err) = run(&exe, "2");
        if code != 0 || out != "waited 718800, marked 4\n" || !all_freed(&err) {
            bad.push(format!(
                "run {i}: exit {code}, stdout {out:?}, stderr {err}"
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {DROP_RUNS} runs went wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The program of [`a_waiter_awaiting_a_promise_finished_on_another_worker_is_woken`] (#2888's
/// `a_million_resolves_in_one_poll_are_rescued_mid_loop`).
const RESOLVES: &str = r#"const MARKED = new Atomic<i64>(0);

async function marker(): Promise<void> {
  MARKED.add(1);
}

async function waiter(a: Promise<i64>, b: Promise<i64>): Promise<i64> {
  const x = await a;
  return x + (await b);
}

async function round(r: i64): Promise<i64> {
  const waiters: Promise<i64>[] = [];
  const firsts: ((v: i64) => void)[] = [];
  const seconds: ((v: i64) => void)[] = [];
  for (let i = 0; i < 1000; i++) {
    const a = Promise.withResolvers<i64>();
    const b = Promise.withResolvers<i64>();
    firsts.push(a.resolve);
    seconds.push(b.resolve);
    waiters.push(spawn(waiter(a.promise, b.promise)));
  }
  // The waiters wait.
  await yieldNow();
  const m = spawn(marker());
  let k: i64 = 0;
  for (let i = 0; i < 100000; i++) {
    if (i % 50 == 0) {
      // The first promise of waiter j, then (50 openings later) its second.
      const j = k >> 1;
      if ((k & 1) == 0) {
        const f = firsts[j];
        f(j);
      } else {
        const f = seconds[j];
        f(j);
      }
      k++;
    } else {
      const p = Promise.withResolvers<i64>();
      p.resolve(i);
    }
  }
  while (MARKED.load() <= r) {}
  await m;
  let sum: i64 = 0;
  for (const v of await Promise.all(waiters)) {
    sum += v;
  }
  return sum;
}

async function main() {
  let sum: i64 = 0;
  for (let r = 0; r < 10; r++) {
    sum += await round(r);
    // The spares go idle and retire; worker 0 becomes lazy again.
    await sleep(40);
  }
  console.log(`waited ${sum}, marked ${MARKED.load()}`);
}
"#;

/// The program of [`a_promise_dropped_while_another_worker_finishes_it_drops_its_result_once`].
const DROPS: &str = r#"const MARKED = new Atomic<i64>(0);
const READY = new Atomic<i64>(-1);

class Val {
  v: i64;
  constructor(v: i64) {
    this.v = v;
  }
}

async function marker(): Promise<void> {
  MARKED.add(1);
}

// Drops `b` as it returns, while the round's task finishes it.
async function waiter(j: i64, a: Promise<Val>, b: Promise<Val>): Promise<i64> {
  const x = await a;
  READY.store(j);
  for (let s: i64 = 0; s < j % 16; s++) {}
  return x.v;
}

// Runs between the finish of waiter j's two promises: waits (a while at most) for the waiter.
async function tick(j: i64, c: Promise<i64>): Promise<void> {
  await c;
  for (let s = 0; s < 1000000 && READY.load() < j; s++) {}
}

async function round(r: i64): Promise<i64> {
  READY.store(-1);
  const waiters: Promise<i64>[] = [];
  const ticks: Promise<void>[] = [];
  const firsts: ((v: Val) => void)[] = [];
  const seconds: ((v: Val) => void)[] = [];
  const thirds: ((v: i64) => void)[] = [];
  for (let j: i64 = 0; j < 600; j++) {
    const a = Promise.withResolvers<Val>();
    const b = Promise.withResolvers<Val>();
    const c = Promise.withResolvers<i64>();
    firsts.push(a.resolve);
    seconds.push(b.resolve);
    thirds.push(c.resolve);
    ticks.push(tick(j, c.promise));
    waiters.push(spawn(waiter(j, a.promise, b.promise)));
  }
  await yieldNow();
  const m = spawn(marker());
  for (let j = 0; j < 600; j++) {
    const f = firsts[j];
    f(new Val(j));
    const c = thirds[j];
    c(j);
    const s = seconds[j];
    s(new Val(j));
  }
  while (MARKED.load() <= r) {}
  await m;
  await Promise.all(ticks);
  let sum: i64 = 0;
  for (const v of await Promise.all(waiters)) {
    sum += v;
  }
  return sum;
}

async function main() {
  let sum: i64 = 0;
  for (let r = 0; r < 4; r++) {
    sum += await round(r);
    await sleep(40);
  }
  console.log(`waited ${sum}, marked ${MARKED.load()}`);
}
"#;

/// Runs of [`SETTLED_ACROSS`] at each worker count.
const SETTLE_RUNS: usize = 5;

/// A task on worker 1 settles `main`'s promise with an object that holds a promise of its own,
/// and `main` hands the object on to a third task the moment it is settled. The settling step
/// (std/lang/promise/settle.velt `fulfillLater`) used to open the promise's latch while its
/// frame still referenced the object: handed on in that window the object was copied, the copy
/// shared the promise inside on `main`'s task, and the frame's own reference was then dropped
/// on worker 1, a holder of a shared promise dropped off its task (an `ICE:`, #3360). The window
/// is a few instructions, so `main`'s std passes this nearly always on a quiet machine (1 run
/// in 30 failed on a loaded one); with the window widened (the settling step spinning 0.3 ms
/// before its frame ends) `main`'s std fails every run and the fix none.
#[test]
fn a_value_settled_from_another_task_is_let_go_before_its_awaiter_sees_it() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "settled_across", SETTLED_ACROSS);
    let mut bad = Vec::new();
    for threads in ["4", "8"] {
        for i in 0..SETTLE_RUNS {
            let (code, out, err) = run(&exe, threads);
            if code != 0 || out != "done 600\n" || !all_freed(&err) {
                bad.push(format!(
                    "{threads} workers, run {i}: exit {code}, stdout {out:?}, stderr {err}"
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} runs went wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The program of [`a_value_settled_from_another_task_is_let_go_before_its_awaiter_sees_it`].
const SETTLED_ACROSS: &str = r#"class Holder {
  p: Promise<number>;
  constructor(p: Promise<number>) {
    this.p = p;
  }
}

// Finishes after `n` turns of its task.
async function soon(n: i64): Promise<number> {
  for (let i: i64 = 0; i < n; i++) {
    await yieldNow();
  }
  return 1;
}

// On worker 1: settles main's promise with an object that holds a promise of this task, and
// returns. The settling step runs at the task's next poll.
async function maker(r: i64, give: (h: Holder) => void): Promise<number> {
  const p = soon(1 + (r % 4));
  give(new Holder(p));
  return 1;
}

// On worker 2: awaits the promise in what it was given.
async function user(h: Holder): Promise<number> {
  return await h.p;
}

async function main() {
  let sum = 0;
  for (let r: i64 = 0; r < 300; r++) {
    const got = Promise.withResolvers<Holder>();
    sum += await spawn(maker(r, got.resolve), { worker: 1 });
    // Handed on the moment it is settled: main is awake, and the task on worker 1 may still be
    // in the step that settled it.
    sum += await spawn(user(await got.promise), { worker: 2 });
  }
  console.log(`done ${sum}`);
}
"#;

/// Runs of [`ARG_TO_SPAWNED_CALL`] and [`COPIES_HANDED_OVER`] at each worker count. Both failed every
/// run before the fix, at one worker too.
const COPY_RUNS: usize = 3;

/// A promise passed to an async closure that is called and spawned at once
/// (`spawn((async (held) => await held)(p))`, #3424). The spawn copies the argument for the task
/// and hands the copy over (its holder forwards to a proxy on this task); the callee then keeps a
/// copy of its argument, made on this task after the hand-over. That copy shared the proxy here,
/// a hub of this task, and the spawned task dropped a handle of it: an `ICE:` every run. A copy
/// of a holder handed over from its task is now handed over too. [`COPIES_HANDED_OVER`] has the
/// same with a record, with the caller awaiting the promise as well, a named async function, and
/// one promise passed to two spawned calls.
#[test]
fn a_copy_of_a_promise_handed_over_from_its_task_is_handed_over_too() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let mut bad = Vec::new();
    for (name, src, want) in [
        ("arg_to_spawned_call", ARG_TO_SPAWNED_CALL, "done 190\n"),
        ("copies_handed_over", COPIES_HANDED_OVER, "done 1140\n"),
        ("settled_before", SETTLED_BEFORE, "done 235\n"),
    ] {
        let exe = build_std(dir.path(), name, src);
        for threads in ["1", "4", "8"] {
            for i in 0..COPY_RUNS {
                let (code, out, err) = run(&exe, threads);
                if code != 0 || out != want || !all_freed(&err) {
                    bad.push(format!(
                        "{name}, {threads} workers, run {i}: exit {code}, stdout {out:?}, stderr {err}"
                    ));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} runs went wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// Promises already settled when they are passed, for
/// [`a_copy_of_a_promise_handed_over_from_its_task_is_handed_over_too`] (the review of #3426): the
/// hand-over's proxy then finished at once, before the callee's copy, which shared it on this task
/// again. Node prints the same sum. The rejected promise gets a handler before it is passed: it
/// is handed over only after the task awaits twice, and Node reports a rejection still without a
/// handler once its microtask queue drains ([`REJECTED_BEFORE`] hands one over at once).
const SETTLED_BEFORE: &str = r#"// A promise that has settled before it is passed to an async closure that is called and spawned at
// once: resolved, awaited before, settled without being awaited, rejected before (the callee
// catches), and resolved by another task before.
async function soon(n: number): Promise<number> {
  await yieldNow();
  return n;
}

async function fails(n: number): Promise<number> {
  await yieldNow();
  throw new Error(`no ${n}`);
}

async function settle(give: (v: number) => void, n: number): Promise<void> {
  give(n);
}

async function main(): Promise<void> {
  let sum = 0;
  for (let r = 0; r < 10; r++) {
    // Resolved.
    const a = Promise.resolve(r);
    sum += await spawn((async (held: Promise<number>): Promise<number> => await held)(a));
    // Awaited before.
    const b = soon(r);
    sum += await b;
    sum += await spawn((async (held: Promise<number>): Promise<number> => await held)(b));
    // Settled, not awaited.
    const c = soon(r);
    await yieldNow();
    await yieldNow();
    sum += await spawn((async (held: Promise<number>): Promise<number> => await held)(c));
    // Rejected before; the callee catches.
    const d = fails(r);
    d.catch((e: Error): number => 0);
    await yieldNow();
    await yieldNow();
    sum += await spawn(
      (async (held: Promise<number>): Promise<number> => {
        try {
          return await held;
        } catch (e) {
          return 1;
        }
      })(d),
    );
    // Resolved by another task before.
    const got = Promise.withResolvers<number>();
    await spawn(settle(got.resolve, r));
    const e = got.promise;
    sum += await spawn((async (held: Promise<number>): Promise<number> => await held)(e));
  }
  console.log(`done ${sum}`);
}
main();
"#;

/// A promise that has rejected already, handed to another task that catches its rejection, is
/// not reported as unhandled: the hand-over handles it. The hand-over's proxy runs first in its
/// task's next poll (so a copy of the holder made right after finds it waiting, [`SETTLED_BEFORE`]),
/// which comes after the task's check of rejections nobody handled; a promise that finished
/// already settles into its hub as it is handed over, as the proxy's first run would settle it.
/// Each program was reported as an unhandled rejection, every run, when the hand-over left that
/// settle to the proxy's first run (the re-review of #3426). Node prints the same.
#[test]
fn a_rejected_promise_handed_to_another_task_is_handled_by_the_hand_over() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let mut bad = Vec::new();
    for (name, src, want) in [
        ("shared_rejected", SHARED_REJECTED, "got 1\n"),
        (
            "shared_rejected_awaited",
            SHARED_REJECTED_AWAITED,
            "got 1 2\n",
        ),
        ("rejected_before", REJECTED_BEFORE, "done 20\n"),
    ] {
        let exe = build_std(dir.path(), name, src);
        for threads in ["1", "4", "8"] {
            for i in 0..COPY_RUNS {
                let (code, out, err) = run(&exe, threads);
                if code != 0 || out != want || !all_freed(&err) {
                    bad.push(format!(
                        "{name}, {threads} workers, run {i}: exit {code}, stdout {out:?}, stderr {err}"
                    ));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} runs went wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// A rejected promise with a second holder (so it is shared), the second handed to a named async
/// function's spawned call (its argument is transferred), for
/// [`a_rejected_promise_handed_to_another_task_is_handled_by_the_hand_over`].
const SHARED_REJECTED: &str = r#"async function failsNow(): Promise<number> {
  throw new Error("f");
}

async function catcher(held: Promise<number>): Promise<number> {
  try {
    return await held;
  } catch (e) {
    return 1;
  }
}

async function main(): Promise<void> {
  const q = failsNow();
  const q2 = q;
  const v = await spawn(catcher(q2));
  console.log(`got ${v}`);
  q.catch((e: Error): number => 0);
}
main();
"#;

/// [`SHARED_REJECTED`] with the caller awaiting the promise too.
const SHARED_REJECTED_AWAITED: &str = r#"async function failsNow(): Promise<number> {
  throw new Error("f");
}

async function catcher(held: Promise<number>): Promise<number> {
  try {
    return await held;
  } catch (e) {
    return 1;
  }
}

async function main(): Promise<void> {
  const q = failsNow();
  const q2 = q;
  const v = await spawn(catcher(q2));
  let w = 0;
  try {
    w = await q;
  } catch (e) {
    w = 2;
  }
  console.log(`got ${v} ${w}`);
}
main();
"#;

/// A promise rejected before it is passed to an async closure that is called and spawned at once
/// (the form of #3424), with no tick in between.
const REJECTED_BEFORE: &str = r#"async function failsNow(n: number): Promise<number> {
  throw new Error(`no ${n}`);
}

async function main(): Promise<void> {
  let sum = 0;
  for (let r = 0; r < 10; r++) {
    const d = failsNow(r);
    sum += await spawn(
      (async (held: Promise<number>): Promise<number> => {
        try {
          return await held;
        } catch (e) {
          return 2;
        }
      })(d),
    );
  }
  console.log(`done ${sum}`);
}
main();
"#;

/// The program of #3424 for [`a_copy_of_a_promise_handed_over_from_its_task_is_handed_over_too`].
const ARG_TO_SPAWNED_CALL: &str = r#"async function soon(n: number): Promise<number> {
  for (let i = 0; i < 3; i++) {
    await yieldNow();
  }
  return n;
}

async function main(): Promise<void> {
  let sum = 0;
  for (let r = 0; r < 20; r++) {
    const p = soon(r);
    const t = spawn((async (held: Promise<number>): Promise<number> => await held)(p));
    sum += await t;
  }
  console.log(`done ${sum}`);
}
main();
"#;

/// The other shapes of [`a_copy_of_a_promise_handed_over_from_its_task_is_handed_over_too`].
const COPIES_HANDED_OVER: &str = r#"type R = { p: Promise<number> };

async function soon(n: number): Promise<number> {
  for (let i = 0; i < 3; i++) {
    await yieldNow();
  }
  return n;
}

async function named(held: Promise<number>): Promise<number> {
  return await held;
}

async function main(): Promise<void> {
  let sum = 0;
  for (let r = 0; r < 20; r++) {
    // A record holding the promise, passed to a spawned call through a closure value.
    const p = soon(r);
    const t = spawn((async (held: R): Promise<number> => await held.p)({ p: p }));
    sum += await t;
    // The caller awaits the promise too, after handing a copy over.
    const q = soon(r);
    const u = spawn((async (held: Promise<number>): Promise<number> => await held)(q));
    sum += await q;
    sum += await u;
    // A named async function: its arguments are transferred, not copied.
    const s = soon(r);
    sum += await spawn(named(s));
    // The same promise to two spawned calls.
    const w = soon(r);
    const a = spawn((async (held: Promise<number>): Promise<number> => await held)(w));
    const b = spawn((async (held: Promise<number>): Promise<number> => await held)(w));
    sum += await a;
    sum += await b;
  }
  console.log(`done ${sum}`);
}
main();
"#;

/// Runs of [`BARE_PROMISE`] and [`RECORD_PROMISE`] at each worker count. Both failed every run
/// before the fix, so a few runs are enough.
const PROMISE_RUNS: usize = 3;

/// A task on worker 1 settles `main`'s promise with a bare promise of its own task, and with an
/// object type holding one. `needsTransfer` said a promise has nothing to transfer, so `resolve`
/// settled at once and copied the transferred promise into the outcome on worker 1: the copy of
/// a holder handed over shares its proxy there, and `main` dropped a handle of a hub of worker 1's
/// task (an `ICE:` every run, #3389). The settling step's own copy after `transfer` did the same
/// once `needsTransfer` was right.
#[test]
fn a_promise_settled_from_another_task_reaches_its_awaiter_handed_over() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let mut bad = Vec::new();
    for (name, src) in [
        ("bare_promise", BARE_PROMISE),
        ("record_promise", RECORD_PROMISE),
    ] {
        let exe = build_std(dir.path(), name, src);
        for threads in ["4", "8"] {
            for i in 0..PROMISE_RUNS {
                let (code, out, err) = run(&exe, threads);
                if code != 0 || out != "done 40\n" || !all_freed(&err) {
                    bad.push(format!(
                        "{name}, {threads} workers, run {i}: exit {code}, stdout {out:?}, stderr {err}"
                    ));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} runs went wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The bare promise of [`a_promise_settled_from_another_task_reaches_its_awaiter_handed_over`]
/// (#3369's review, `p2h_bare_promise_temp`).
const BARE_PROMISE: &str = r#"async function soon(n: i64): Promise<number> {
  for (let i: i64 = 0; i < n; i++) {
    await yieldNow();
  }
  return 1;
}

// On worker 1: settles main's promise with a promise of this task, made for the call.
async function maker(give: (p: Promise<number>) => void): Promise<number> {
  give(soon(2));
  for (let y: i64 = 0; y < 6; y++) {
    await yieldNow();
  }
  return 1;
}

async function main() {
  let sum = 0;
  for (let r: i64 = 0; r < 20; r++) {
    const got = Promise.withResolvers<Promise<number>>();
    const mk = spawn(maker(got.resolve), { worker: 1 });
    const p = await got.promise;
    sum += await p;
    sum += await mk;
  }
  console.log(`done ${sum}`);
}
"#;

/// The object type holding a promise of
/// [`a_promise_settled_from_another_task_reaches_its_awaiter_handed_over`] (#3369's review,
/// `p6_record`): `main` hands it on to a task on worker 2.
const RECORD_PROMISE: &str = r#"type R = { p: Promise<number> };

async function soon(n: i64): Promise<number> {
  for (let i: i64 = 0; i < n; i++) {
    await yieldNow();
  }
  return 1;
}

// On worker 1: settles main's promise with a record holding a promise of this task.
async function maker(give: (r: R) => void): Promise<number> {
  give({ p: soon(2) });
  for (let y: i64 = 0; y < 6; y++) {
    await yieldNow();
  }
  return 1;
}

// On worker 2: awaits the promise in what it was given.
async function user(r: R): Promise<number> {
  return await r.p;
}

async function main() {
  let sum = 0;
  for (let r: i64 = 0; r < 20; r++) {
    const got = Promise.withResolvers<R>();
    const mk = spawn(maker(got.resolve), { worker: 1 });
    sum += await spawn(user(await got.promise), { worker: 2 });
    sum += await mk;
  }
  console.log(`done ${sum}`);
}
"#;

/// Input that comes in while the rejection's turn runs (#4147 review): a promise moved to a task
/// that claims it after a file read, whose result the blocking pool gives during the rejecting
/// turn's 200 ms computation (`VELT_SCHED_HANDLE_PAUSE=give` holds the give 50 ms, so it comes in
/// then however fast the read is). Node runs an I/O callback as a later macrotask, so the
/// rejection is reported first: no output, `Uncaught Boom [Error]: late`, exit 1 (the Node twin
/// is the same program with `spawn(x, opts)` as `x`, reading `process.execPath`, which is slow
/// enough to end during the computation). Both tasks are pinned to worker 0, so nothing runs
/// beside the rejecting turn at any worker count. Before the classing by cause
/// (std/lang/hooks/sched_turn_fresh.velt) the claimer, queued at the flip, counted as the turn's
/// work and took the rejection: `late claim took it`, `after`, exit 0.
///
/// `landing` holds each move of the monitor's (a rescue of worker 0, stalled in the computation:
/// the claimer is pinned, so its rescue sends it back) for 50 ms after its tasks are queued again.
/// The claimer's run, a later turn's, then starts while the decision waits for the move only; it
/// ran and its claim counted, though the turn's work was all done (#4429).
///
/// `flipped` holds `landing`'s windows and also the listing, after its flip, until the monitor's
/// next move of worker 0's tasks begins, at most a second: the move then began after the flip,
/// worker 0's boundary acknowledges the flip before it runs the claimer the move sent back, and
/// the claimer's run, a later turn's that no acknowledgement sends to `beforeRun`, took the
/// rejection (#4429). On a loaded machine the hold may end at its cap instead, with `main`'s wake
/// queued on worker 0 too and a move under way: the claimer's run took the rejection then as
/// well, waiting for moves only while worker 0 held nothing else (#4443 review). Every later
/// turn's run now tries the decision and waits for the moves, so either case is checked.
///
/// The windows put the read's end inside the turn only while worker 0 gets back to its queue
/// within them: a worker held longer (a loaded machine) lets the read end before the turn
/// starts, and the claim then counts, in Node as well. The program says so (`read ended first`),
/// and such a run is checked against that order's output instead.
#[test]
fn input_queued_during_the_rejecting_turn_is_a_later_turn() {
    if !cfg!(unix) || !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "input_queued", INPUT_QUEUED);
    let mut bad = Vec::new();
    for window in ["give", "landing", "flipped"] {
        input_queued_runs(&exe, Some(window), &mut bad);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The program of [`input_queued_during_the_rejecting_turn_is_a_later_turn`] with a task spawned
/// on worker 0 in the rejecting turn, before the rejection (#4443 review), with no window: worker
/// 0 took the claimer, queued by no turn, from its queue before the spawned task, the turn's own
/// work, and only its acknowledgement of the flip, after that pop, put the turn's work first. The
/// claim ran before the spawned task, and counted: `late claim took it`, `after`, exit 0, at 4 and
/// 8 workers in every run. Node runs the spawned task's first step first, and reports.
#[test]
fn a_task_the_rejecting_turn_spawns_runs_before_a_later_turns_claim() {
    if !cfg!(unix) || !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let ticker = "async function ticker(): Promise<void> {\n  await sleep(400);\n}\n\n";
    let src = INPUT_QUEUED
        .replace(
            "async function run(",
            &format!("{ticker}async function run("),
        )
        .replace(
            "  go.resolve();\n",
            "  void spawn(ticker(), { worker: 0 });\n  go.resolve();\n",
        );
    assert!(src.contains("void spawn(ticker()"));
    let exe = build_std(dir.path(), "spawned_in_turn", &src);
    let mut bad = Vec::new();
    input_queued_runs(&exe, None, &mut bad);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Runs an [`INPUT_QUEUED`] program 5 times at 1, 4 and 8 workers under `window`
/// (`VELT_SCHED_HANDLE_PAUSE`), and adds each run that is not Node's order to `bad`.
fn input_queued_runs(exe: &Path, window: Option<&str>, bad: &mut Vec<String>) {
    for threads in ["1", "4", "8"] {
        for i in 1..=5 {
            let mut c = command(exe);
            c.env("VELT_THREADS", threads)
                .env("VELT_RC_STATS", "1")
                .env_remove("VELT_RESCUE")
                .env_remove("VELT_SCHEDULER");
            match window {
                Some(w) => c.env("VELT_SCHED_HANDLE_PAUSE", w),
                None => c.env_remove("VELT_SCHED_HANDLE_PAUSE"),
            };
            let o = c.output().unwrap();
            let (out, err) = (
                String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
                String::from_utf8_lossy(&o.stderr).into_owned(),
            );
            // A worker held past the window: the read ended before the turn, and the claim is
            // Node's too. Otherwise the read ended inside the turn, and the rejection is reported.
            let ok = if out.starts_with("read ended first\n") {
                o.status.code() == Some(0) && out == "read ended first\nlate claim took it\nafter\n"
            } else {
                o.status.code() == Some(1)
                    && out.is_empty()
                    && err.contains("Uncaught Boom [Error]: late")
            };
            if !ok {
                bad.push(format!(
                    "{}, {threads} workers, run {i}: exit {:?}, stdout {out:?}, stderr {err}",
                    window.unwrap_or("no window"),
                    o.status.code()
                ));
            }
        }
    }
}

/// The program of [`input_queued_during_the_rejecting_turn_is_a_later_turn`].
const INPUT_QUEUED: &str = r#"import { readFile } from "velt/fs";
import { tmpdir } from "velt/os";
import { uuidv4 } from "velt/random/uuid";

class Boom extends Error {}

function spin(ms: number): void {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

async function rejectsAfterInput(go: Promise<void>): Promise<number> throws Boom {
  await go;
  // The claimer's read ends meanwhile: its result comes in while this turn runs.
  spin(200);
  throw new Boom("late");
}

// The read ended before the rejection's turn began: the claim that follows counts, in Node too.
const READ_ENDED = new Atomic<i64>(0);

async function claimAfterRead(f: string, q: Promise<number>): Promise<void> {
  try {
    await readFile(f);
  } catch (e) {}
  READ_ENDED.store(1, "seqcst");
  try {
    await q;
  } catch (e) {
    console.log("late claim took it");
  }
}

async function run(f: string): Promise<void> {
  const go = Promise.withResolvers<void>();
  const q = rejectsAfterInput(go.promise);
  void spawn(claimAfterRead(f, q), { worker: 0 });
  // The claimer starts its read; then the rejection's turn.
  await yieldNow();
  if (READ_ENDED.load("seqcst") === 1) {
    console.log("read ended first");
  }
  go.resolve();
}

async function main(): Promise<void> {
  void spawn(run(`${tmpdir()}/velt-missing-${uuidv4()}`), { worker: 0 });
  await sleep(300);
  console.log("after");
}

await main();
"#;
