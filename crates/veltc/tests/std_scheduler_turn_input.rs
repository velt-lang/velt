//! A handed-over rejection's decision against later turns' work on worker 0 (#4429): input that
//! comes in while the rejecting turn runs, a task the turn spawns, and later turns' tasks around a
//! claim. Node reports the rejection, or orders the work, as each test says; the programs run at
//! 1, 4 and 8 workers with the block count (`VELT_RC_STATS=1`).

use std::path::{Path, PathBuf};

use no_window::command;

mod no_window;
mod runtime_support;
mod test_dir;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Workers only start where `#sched-thread` has threads (macOS, Linux and Windows).
fn has_threads() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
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

/// Later turns' tasks keep their order when one of them is taken before the turn's work and goes
/// back behind it (#4429): three reads on worker 0, of 4, 12 and 24 MB, end in that order while a
/// rejecting turn runs whose rejection a task spawned in it claims. The first read's task, taken
/// before the worker's acknowledgement of the flip, went back to the end of the second queue,
/// behind the other two: `caught B C A`, at 4 and 8 workers in every run. Node (the same program
/// with `spawn(x, opts)` as `x`, `yieldNow` as `setImmediate`) and one worker print `caught A B C
/// after`.
///
/// The pool's reads end in the order of their sizes only on an idle machine: the window `ordered`
/// (sched_debug.velt) has them give their results in the order they started. A worker held back
/// after its `yieldNow` (a loaded machine) lets a read end before the turn starts, and its task
/// then runs ahead of the turn, in Node as well: the program says so (`A ended first`), and such a
/// run is checked against that order (`A ended first`, `caught`, `B`, `C`). The monitor's moves
/// are on: the tasks a move of a stalled worker's queues leaves to it go back ahead of those woken
/// meanwhile (#4454, sched_rescue_back.velt).
#[test]
fn a_later_turns_task_sent_back_keeps_its_place() {
    if !cfg!(unix) || !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "three_reads", THREE_READS);
    let mut bad = Vec::new();
    order_runs(
        &exe,
        &["1", "4", "8"],
        dir.path(),
        Some("ordered"),
        &mut bad,
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Later turns' tasks woken in order while a decision waits run in that order (#4429): a task on
/// worker 1 resolves the promises three tasks on worker 0 wait for, A's, B's and C's, while worker
/// 0's rejecting turn runs. Worker 0 takes those wakes after its acknowledgement of the flip: A's
/// into its slot, B's and C's onto its input. The acknowledgement had set the slot's run count to
/// its limit, to keep the slot's lock-free take from going ahead of the turn's work, and at the
/// limit a pop puts the slot's task behind the input: `caught B C A` at 2, 4 and 8 workers in every
/// run, `A B C` without the rejection. Node's order, as for wakes from I/O, is `caught A B C`.
/// The turn computes until the waker has woken all three (200 ms at least), not for a fixed time:
/// a waker that a loaded machine runs late still wakes them during the turn (#4675).
#[test]
fn a_later_turns_task_in_the_slot_keeps_its_place() {
    if !cfg!(unix) || !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "three_wakes", THREE_WAKES);
    let mut bad = Vec::new();
    // Two workers at least: the waker runs beside worker 0's turn.
    order_runs(&exe, &["2", "4", "8"], dir.path(), None, &mut bad);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Runs `exe` 5 times at each of `threads` workers, the monitor's moves on, under `window`
/// (`VELT_SCHED_HANDLE_PAUSE`), and adds each run not in the order [`in_order`] takes to `bad`.
fn order_runs(
    exe: &Path,
    threads: &[&str],
    dir: &Path,
    window: Option<&str>,
    bad: &mut Vec<String>,
) {
    for threads in threads {
        for i in 1..=5 {
            let mut c = command(exe);
            c.env("VELT_THREADS", threads)
                .env("VELT_RC_STATS", "1")
                .env_remove("VELT_RESCUE")
                .env("TMPDIR", dir)
                .env_remove("VELT_SCHEDULER");
            match window {
                Some(w) => c.env("VELT_SCHED_HANDLE_PAUSE", w),
                None => c.env_remove("VELT_SCHED_HANDLE_PAUSE"),
            };
            let o = c.output().unwrap();
            let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
            if o.status.code() != Some(0) || !in_order(&out) {
                bad.push(format!(
                    "{threads} workers, run {i}: exit {:?}, stdout {out:?}, stderr {}",
                    o.status.code(),
                    String::from_utf8_lossy(&o.stderr)
                ));
            }
        }
    }
}

/// Whether `out` is `caught A B C after`, or the same order with the first tasks before `caught`
/// for the reads that ended before the turn began (`A ended first`).
fn in_order(out: &str) -> bool {
    let lines: Vec<&str> = out.lines().collect();
    let early = lines
        .iter()
        .take_while(|l| l.ends_with(" ended first"))
        .count();
    let names = ["A", "B", "C"];
    let mut want: Vec<String> = names[..early.min(3)]
        .iter()
        .map(|n| format!("{n} ended first"))
        .collect();
    want.push("caught".into());
    want.extend(names[early.min(3)..].iter().map(|n| n.to_string()));
    want.push("after".into());
    out.ends_with('\n') && lines == want
}

/// The program of [`a_later_turns_task_sent_back_keeps_its_place`].
const THREE_READS: &str = r#"import { readFile, writeFile } from "velt/fs";
import { tmpdir } from "velt/os";

class Boom extends Error {}

// Set once the rejecting turn has begun.
const STARTED = new Atomic<i64>(0);

function spin(ms: number): void {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

async function rejects(go: Promise<void>): Promise<number> throws Boom {
  await go;
  STARTED.store(1, "seqcst");
  // The reads end meanwhile; the window gives their results in the order they started.
  spin(200);
  throw new Boom("x");
}

async function ticker(path: string, name: string): Promise<void> {
  try {
    await readFile(path);
  } catch (e) {}
  // A read that ended before the turn (a busy machine held worker 0) ran before it.
  console.log(STARTED.load("seqcst") === 0 ? `${name} ended first` : name);
}

async function claim(q: Promise<number>): Promise<void> {
  try {
    await q;
  } catch (e) {
    console.log("caught");
  }
}

async function run(dir: string): Promise<void> {
  const go = Promise.withResolvers<void>();
  const q = rejects(go.promise);
  const ta = spawn(ticker(`${dir}/abc-a`, "A"), { worker: 0 });
  const tb = spawn(ticker(`${dir}/abc-b`, "B"), { worker: 0 });
  const tc = spawn(ticker(`${dir}/abc-c`, "C"), { worker: 0 });
  // The reads start; then the rejection's turn.
  await yieldNow();
  const tq = spawn(claim(q), { worker: 0 });
  go.resolve();
  await ta;
  await tb;
  await tc;
  await tq;
}

async function main(): Promise<void> {
  const dir = tmpdir();
  await writeFile(`${dir}/abc-a`, "a".repeat(4000000));
  await writeFile(`${dir}/abc-b`, "b".repeat(12000000));
  await writeFile(`${dir}/abc-c`, "c".repeat(24000000));
  await spawn(run(dir), { worker: 0 });
  console.log("after");
}

await main();
"#;

/// The program of [`a_later_turns_task_in_the_slot_keeps_its_place`].
const THREE_WAKES: &str = r#"class Boom extends Error {}

// Set once the rejecting turn has begun: the waker's signal.
const STARTED = new Atomic<i64>(0);
// Set once the waker has woken A, B and C: the turn's signal.
const WOKEN = new Atomic<i64>(0);

async function rejects(go: Promise<void>): Promise<number> throws Boom {
  await go;
  STARTED.store(1, "seqcst");
  // The waker on worker 1 wakes A, B and C meanwhile, in that order: the turn computes until it
  // has, and 200 ms at least, however late a loaded machine runs the waker (at most 10 s).
  const start = performance.now();
  while (
    (WOKEN.load("seqcst") === 0 || performance.now() < start + 200) &&
    performance.now() < start + 10000
  ) {}
  throw new Boom("x");
}

async function ticker(woken: Promise<void>, name: string): Promise<void> {
  await woken;
  console.log(name);
}

async function waker(a: () => void, b: () => void, c: () => void): Promise<void> {
  // At most 10 s: the turn begins long before.
  const end = performance.now() + 10000;
  while (STARTED.load() === 0 && performance.now() < end) {}
  a();
  b();
  c();
  WOKEN.store(1, "seqcst");
}

async function claim(q: Promise<number>): Promise<void> {
  try {
    await q;
  } catch (e) {
    console.log("caught");
  }
}

async function run(): Promise<void> {
  const go = Promise.withResolvers<void>();
  let a: () => void = () => {};
  let b: () => void = () => {};
  let c: () => void = () => {};
  const pa = new Promise<void>((res) => {
    a = res;
  });
  const pb = new Promise<void>((res) => {
    b = res;
  });
  const pc = new Promise<void>((res) => {
    c = res;
  });
  const q = rejects(go.promise);
  const ta = spawn(ticker(pa, "A"), { worker: 0 });
  const tb = spawn(ticker(pb, "B"), { worker: 0 });
  const tc = spawn(ticker(pc, "C"), { worker: 0 });
  const w = spawn(waker(a, b, c), { worker: 1 });
  // The tickers wait; then the rejection's turn.
  await yieldNow();
  const tq = spawn(claim(q), { worker: 0 });
  go.resolve();
  await w;
  await ta;
  await tb;
  await tc;
  await tq;
}

async function main(): Promise<void> {
  await spawn(run(), { worker: 0 });
  console.log("after");
}

await main();
"#;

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
