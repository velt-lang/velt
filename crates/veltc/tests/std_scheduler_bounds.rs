//! The executor in Velt with more than one worker, or against a copy of std with a module added:
//! each program checks one thing of its build (the
//! worker count's bound, a latch's buffer of wakers, a wake delivered while worker 0 decides the
//! program's end). Split from std_scheduler.rs by size.

use std::path::Path;

use no_window::command;

#[path = "std_scheduler_bounds/held.rs"]
mod held;
mod no_window;
mod rc_stats;
mod test_dir;
#[path = "std_scheduler_bounds/window.rs"]
mod window;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Workers start only where `#sched-thread` has threads (macOS, Linux and Windows).
fn has_threads() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// `src` built (against the std in `std_dir`, or the repository's) and
/// run with each `(VELT_THREADS, VELT_DEBUG_ALLOC)` of `runs`: exit code and output of each.
fn std_runs(name: &str, src: &str, std_dir: Option<&Path>, runs: &[(&str, &str)]) -> Vec<String> {
    std_runs_with(name, src, std_dir, runs, &[])
}

/// [`std_runs`] with more variables (`env`) for each run.
fn std_runs_with(
    name: &str,
    src: &str,
    std_dir: Option<&Path>,
    runs: &[(&str, &str)],
    env: &[(&str, &str)],
) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let exe = dir
        .path()
        .join(format!("{name}{}", if cfg!(windows) { ".exe" } else { "" }));
    let mut build = command(env!("CARGO_BIN_EXE_velt"));
    build
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path());
    if let Some(std_dir) = std_dir {
        build.env("VELT_STD", std_dir);
    }
    let o = build.output().unwrap();
    assert!(
        o.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    runs.iter()
        .map(|(threads, debug_alloc)| {
            let o = command(&exe)
                .env("VELT_THREADS", threads)
                .env("VELT_DEBUG_ALLOC", debug_alloc)
                .env_remove("VELT_RESCUE")
                .envs(env.iter().copied())
                .output()
                .unwrap();
            format!(
                "{:?} {}{}",
                o.status.code(),
                String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
                String::from_utf8_lossy(&o.stderr)
            )
        })
        .collect()
}

/// `VELT_THREADS` above 4096 is taken for a typo, like one that is not a number: the online
/// cores. The bound is checked after each digit (5000 got through when it was checked before
/// the last one).
#[test]
fn velt_threads_past_the_bound_runs_on_the_cores() {
    if !has_threads() {
        return;
    }
    let src = r#"import { workerCount } from "velt/task";

async function main() {
  console.log(`workers: ${workerCount()}`);
}
"#;
    let runs = std_runs(
        "worker_bound",
        src,
        None,
        &[
            ("x", "0"),
            ("5000", "0"),
            ("4097", "0"),
            ("40960", "0"),
            ("8", "0"),
        ],
    );
    assert_eq!(runs[4], "Some(0) workers: 8\n", "VELT_THREADS=8");
    assert!(!runs[0].contains("workers: 5000"), "{}", runs[0]);
    for (run, v) in runs[1..4].iter().zip(["5000", "4097", "40960"]) {
        assert_eq!(
            run, &runs[0],
            "VELT_THREADS={v} runs on the cores, as one not a number"
        );
    }
}

/// A latch opened with many waiters of other tasks while several workers run (sched_latch.velt
/// `openAs`): their wakers go to a buffer grown 4, 8, 16, 32, 64 and freed after each growth and
/// at the end, each free with the size the block was made with, which the debug runtime's
/// allocator checks (`VELT_DEBUG_ALLOC=1` aborts on a wrong size). No std caller has two
/// waiters on one latch (a promise's settlement waits once), so the program reaches the latch
/// through a module added to a copy of std.
#[test]
fn a_latch_with_many_waiters_frees_its_waker_buffer_by_size() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let std_dir = dir.path().join("std");
    copy_dir(&manifest().join("../../std"), &std_dir);
    std::fs::create_dir_all(std_dir.join("latch_probe")).unwrap();
    std::fs::write(std_dir.join("latch_probe/index.velt"), LATCH_PROBE).unwrap();
    let runs = std_runs(
        "latch_many",
        LATCH_MANY,
        Some(&std_dir),
        &[("4", "1"), ("1", "1")],
    );
    for (run, threads) in runs.iter().zip(["4", "1"]) {
        assert_eq!(run, "Some(0) sum 2080\n", "VELT_THREADS={threads}");
    }
}

/// Worker 0's end-of-program scan (sched_end.velt `quiet`) against a wake delivered meanwhile by
/// another worker. The scan ends the program when every other worker is parked with nothing
/// queued, no wait is linked into a socket and no worker was woken during the scan; a worker that
/// unlinked a wait (or fired a sleep) before its task was queued, while still marked parked, made
/// it end the program with `main` waiting: exit 0, its output lost (#2723 on Windows, #2836 on a
/// Mac). The fix has two halves. A parked worker counts itself awake as soon as its reactor's
/// wait returns, before it delivers events or fires timers (sched_io.velt `park`): that covers a
/// delivery and a worker's own sleep. A wait leaves the count of linked waits only after its wake,
/// and the scan reads that count before the queues (sched_io_wait.velt `wakeAll`, `expire`,
/// sched_end.velt `busy`): that covers a delivery too, and the waits a worker expires on its way
/// to park, with its park word up.
///
/// The fixed copies of std pause to make a scan in the window likely: 200 ms before a delivery's
/// wakes and 400 ms after its count, 100 ms before a worker with timed waits expires them on its
/// way to park and 400 ms in an expiry between the unlink and the wake, 300 ms in the scan between
/// the count and the queues (and [`patch_sleep`]'s for a sleep). In each program a task pinned to
/// a third worker ends during such a pause, which makes worker 0 scan then (a worker going idle
/// wakes it): a reader and a writer ([`WAKE_SCAN`]; in [`SELF_SCAN`] worker 0's own sleep starts
/// the scan), a task taking turns with a connection it follows (`join`, [`FOLLOWS`], the program
/// where Windows lost its output), a timed wait that expires ([`DEADLINE`]) and a sleep
/// ([`SLEEPER`]). A run whose scan came before or after the pauses tested nothing, so each pause
/// on worker 1 marks itself and a scan that finds the mark says so ([`window`]): a fixed copy must
/// be seen in its window in one run at least. The copies without parts of the fix show which
/// window each covers: in [`a_scan_without_the_fix_ends_the_program_early`] each ends the program
/// early where it must ("Some(0) ", nothing printed), in most runs: worker 1 and the scan wait for
/// each other there instead of pausing ([`held::patch_held`]).
/// Runs of each program of both tests.
const BROKEN_RUNS: usize = 8;

/// How many of them must end early without part of the fix. Not all: the system decides when the
/// threads run, and on macOS and Windows a run of `sleep_unguarded` in some hundred misses its window
/// (#5332). That the end comes early at all is what the control is for: with the fix no run does.
const BROKEN_ENDS: usize = 5;

/// The fixed copies, in the gate: each prints in every run.
#[test]
fn a_wake_delivered_while_worker_0_scans_keeps_the_program_alive() {
    wake_during_scan(false);
}

/// The copies without parts of the fix, which must end the program early in [`BROKEN_ENDS`] of
/// [`BROKEN_RUNS`] runs: the test's negative control. It builds five copies of std (minutes in a
/// debug build), so the nightly's `flake` job runs it (`controls`) on Windows and macOS, not the
/// gate (#3495).
#[test]
#[ignore = "negative control, five std copies built: the nightly flake job runs it (#3495)"]
fn a_scan_without_the_fix_ends_the_program_early() {
    wake_during_scan(true);
}

/// The variants of [`a_wake_delivered_while_worker_0_scans_keeps_the_program_alive`]: the
/// programs that must end early (`broken`), or the ones that must print in every run.
fn wake_during_scan(broken: bool) {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    // (variant, [(program, whether it ends early)]).
    let variants: [(&str, &[(&str, bool)]); 8] = [
        (
            "fixed",
            &[
                ("wake_scan", false),
                ("self_scan", false),
                ("follows", false),
                ("deadline", false),
            ],
        ),
        // Neither half for a delivery: the count dropped before the wake, the worker parked.
        ("unguarded", &[("wake_scan", true), ("follows", true)]),
        // The worker counts itself awake: enough on its own.
        ("awake_only", &[("wake_scan", false)]),
        // The count after the wake and read before the queues: enough on its own.
        ("order_only", &[("wake_scan", false), ("self_scan", false)]),
        // The order's half with the queues read before the count.
        ("queues_first", &[("self_scan", true)]),
        // An expiry before the worker waits, counted out before its wake.
        ("expire_first", &[("deadline", true)]),
        // A worker woken by its own sleep (its pauses only, `patch_sleep`): awake at once...
        ("sleep_fixed", &[("sleeper", false)]),
        // ...or, without the first half, read parked after its sleep left the timers.
        ("sleep_unguarded", &[("sleeper", true)]),
    ];
    for (variant, programs) in variants {
        if !programs.iter().any(|&(_, ends_early)| ends_early == broken) {
            continue;
        }
        let std_dir = dir.path().join(format!("std_{variant}"));
        copy_dir(&manifest().join("../../std"), &std_dir);
        patch_std(&std_dir, variant);
        for &(program, ends_early) in programs.iter().filter(|&&(_, e)| e == broken) {
            let (src, want) = match program {
                "wake_scan" => (WAKE_SCAN, "Some(0) read x\n"),
                "self_scan" => (SELF_SCAN, "Some(0) read x\n"),
                "follows" => (FOLLOWS, "Some(0) a! b!\n"),
                "sleeper" => (SLEEPER, "Some(0) slept\n"),
                _ => (DEADLINE, "Some(0) readable false\n"),
            };
            // A copy without part of the fix holds each run in its window (`held::patch_held`):
            // it ends early in most runs. The fixed copies must print in every run, and be seen
            // in their window in one at least (`window::judge`).
            let runs = || {
                std_runs_with(
                    &format!("{program}_{variant}"),
                    src,
                    Some(&std_dir),
                    &[("4", "0"); BROKEN_RUNS],
                    &[("VELT_RESCUE", "0")],
                )
            };
            if ends_early {
                let runs = runs();
                let early = runs.iter().filter(|run| *run == "Some(0) ").count();
                let printed = runs.iter().filter(|run| *run == want).count();
                assert!(
                    early >= BROKEN_ENDS && early + printed == BROKEN_RUNS,
                    "{variant}, {program}: ended early in {early} of {BROKEN_RUNS} runs, not in \
                     {BROKEN_ENDS} or more: {runs:?}"
                );
            } else {
                let what = format!("{variant}, {program}");
                window::judge(&what, window::SCAN_SEEN, want, runs);
            }
        }
    }
}

/// The scan's second look (#4237), left out of the copies that show what one part of the fix
/// does: with it, most windows are covered twice.
const SECOND_LOOK: &str = " || busy(e, e, false)";

/// Patches the std copy at `std_dir` for a variant of
/// [`a_wake_delivered_while_worker_0_scans_keeps_the_program_alive`]: the pauses, then the parts
/// of the fix the variant leaves out.
fn patch_std(std_dir: &Path, variant: &str) {
    match variant {
        "sleep_fixed" => return patch_sleep(std_dir),
        "unguarded" | "queues_first" | "expire_first" | "sleep_unguarded" => {
            return held::patch_held(std_dir, variant);
        }
        _ => {}
    }
    let mut wait = read_std(std_dir, "lang/hooks/sched_io_wait.velt");
    // The wakes and the count of linked waits (sched_io_waiter.velt `wakeSome`, `waiting`).
    let mut waiter = read_std(std_dir, "lang/hooks/sched_io_waiter.velt");
    let mut io = read_std(std_dir, "lang/hooks/sched_io.velt");
    let mut end = read_std(std_dir, "lang/hooks/sched_end.velt");
    window::marked_pause(&mut wait, "now()");
    window::marked_pause(&mut waiter, "wt.now()");
    let imports = "import * as io from \"./sched_io\";\n";
    patch(
        &mut waiter,
        imports,
        &format!("{imports}import * as wt from \"./sched_io_wait\";\n"),
    );
    window::marked_pause(&mut io, "wt.now()");
    end.push_str(&PAUSE.replace("now()", "wt.now()"));
    window::marked_scan(&mut end);
    patch(
        &mut waiter,
        "  let n: isize = 0;\n",
        "  let n: isize = 0;\n  pause(200);\n",
    );
    patch(
        &mut waiter,
        "  waiting(-n);\n}\n",
        "  waiting(-n);\n  pause(400);\n}\n",
    );
    let detached = "    const linked = detach(f);\n";
    patch(&mut wait, detached, &format!("{detached}    pause(400);\n"));
    let expire = "  let ms = wt.expire(b);\n";
    patch(
        &mut io,
        expire,
        &format!("  if (m.ld(b + IO_TIMERS) !== 0) {{\n    pause(100);\n  }}\n{expire}"),
    );
    let pause = "  pause(300);\n";
    let in_order = format!("{SCAN_WAITS}{SCAN_QUEUES}");
    if variant != "fixed" {
        patch(&mut end, SECOND_LOOK, "");
    }
    match variant {
        "awake_only" => {
            patch(
                &mut waiter,
                "  pause(200);\n",
                &format!("{COUNT_FIRST}  pause(200);\n"),
            );
            patch(&mut waiter, "  waiting(-n);\n", "");
            patch(
                &mut end,
                &in_order,
                &format!("{SCAN_QUEUES}{pause}{SCAN_WAITS}"),
            );
        }
        "order_only" => {
            patch(&mut io, AWAKE, "");
            patch(
                &mut end,
                &in_order,
                &format!("{SCAN_WAITS}{pause}{SCAN_QUEUES}"),
            );
        }
        _ => patch(
            &mut end,
            &in_order,
            &format!("{SCAN_WAITS}{pause}{SCAN_QUEUES}"),
        ),
    }
    std::fs::write(std_dir.join("lang/hooks/sched_io_wait.velt"), wait).unwrap();
    std::fs::write(std_dir.join("lang/hooks/sched_io_waiter.velt"), waiter).unwrap();
    std::fs::write(std_dir.join("lang/hooks/sched_io.velt"), io).unwrap();
    std::fs::write(std_dir.join("lang/hooks/sched_end.velt"), end).unwrap();
}

/// Patches the std copy at `std_dir` for [`SLEEPER`] with the fix: pauses of 200 ms after a
/// worker other than worker 0 returns from its reactor's wait with no event (its timer's), 400 ms
/// in a sleep's expiry between leaving the timers and waking its task, 300 ms in the scan between
/// worker 1's park word and its timers once a timer woke a worker.
fn patch_sleep(std_dir: &Path) {
    let mut io = read_std(std_dir, "lang/hooks/sched_io.velt");
    let mut sleep = read_std(std_dir, "lang/hooks/sched_sleep.velt");
    let mut end = read_std(std_dir, "lang/hooks/sched_end.velt");
    window::marked_pause(&mut io, "wt.now()");
    window::marked_pause(&mut sleep, "clock()");
    end.push_str(&PAUSE.replace("now()", "wt.now()"));
    window::marked_scan(&mut end);
    // The scan's pause only while a timer's wake is in its pause (not in an earlier scan).
    io.push_str("export const TIMED_OUT = new Atomic<bool>(false);\n");
    let after = "  if (n === 0 && b !== (IO.load(\"relaxed\") as usize)) {\n    TIMED_OUT.store(true, \"seqcst\");\n    pause(200);\n  }\n";
    patch(&mut io, AWAKE, &format!("{AWAKE}{after}"));
    let unlinked = "    unlinkPending(b, f);\n";
    patch(
        &mut sleep,
        unlinked,
        &format!("{unlinked}    pause(400);\n"),
    );
    patch(&mut end, SECOND_LOOK, "");
    patch(
        &mut end,
        "  return waits(w);\n",
        "  if (io.TIMED_OUT.load(\"seqcst\") && w === t.worker(1)) {\n    pause(300);\n  }\n  return waits(w);\n",
    );
    std::fs::write(std_dir.join("lang/hooks/sched_io.velt"), io).unwrap();
    std::fs::write(std_dir.join("lang/hooks/sched_sleep.velt"), sleep).unwrap();
    std::fs::write(std_dir.join("lang/hooks/sched_end.velt"), end).unwrap();
}

/// A parked worker counting itself awake after its reactor's wait (sched_io.velt `wait`): the
/// fix's first half.
const AWAKE: &str =
    "  if (parkWord !== 0) {\n    m.store32(parkWord, 0);\n    m.incOrdered(wakes);\n  }\n";

/// The scan's read of the linked waits (sched_end.velt `busy`).
const SCAN_WAITS: &str = "  if (ioWaits(g) || (stdUsed(\"nodeTimers\") && alive.passWaits())) {\n    return true;\n  }\n";

/// The scan's read of the workers (sched_end.velt `busy`).
const SCAN_QUEUES: &str = "  const n = m.load(g + t.E_STARTED);\n  for (let i: usize = 0; i < n; i++) {\n    if (workerBusy(t.worker(i), self, asking)) {\n      return true;\n    }\n  }\n";

/// A delivery's waits counted out before their wakes (sched_io_waiter.velt `wakeSome`), not after.
const COUNT_FIRST: &str =
    "  for (let x = w; x !== 0; x = m.ld(x + W_NEXT)) {\n    waiting(-1);\n  }\n";

/// A pause of `ms` milliseconds, spinning, for the std copies of
/// [`a_wake_delivered_while_worker_0_scans_keeps_the_program_alive`] (sched_io.velt and
/// sched_end.velt read the clock as `wt.now()`).
const PAUSE: &str = "
function pause(ms: u64): void {
  const until = now() + ms * 1000000;
  while (now() < until) {}
}
";

/// The import of the process static the std copies mark their stages in.
const ENV_OWN_IMPORT: &str = "import { ENV_OWN } from \"velt/lang/hooks/process_statics\";\n";

/// The import of std's writer, for a std copy that says a run was not staged.
const WRITE_IMPORT: &str = "import { processWrite } from \"velt/lang/hooks/process\";\n";

/// For sched_run_done.velt's copy ([`a_task_ending_last_on_another_worker_frees_its_block_first`]):
/// waits until the program's end has frozen the block counts (bit 16 of the process static
/// `ENV_OWN`, set by heap_check.velt's copy); ten seconds at most, then says so.
const UNTIL_FINISHED: &str = "
function untilFinished(): void {
  const until = now() + 10000 * 1000000;
  while ((ENV_OWN.load(\"acquire\") & 16) === 0) {
    if (now() >= until) {
      processWrite(2, \"last task not staged: the counts were not frozen\\n\");
      return;
    }
  }
}
";

/// [`WAKE_SCAN`] where worker 0 starts the scan itself: `main` waits for the writer, which ends
/// right after it wrote, then sleeps 100 ms on worker 0 and parks again with the reader's
/// delivery in its pauses. A worker going idle no longer wakes worker 0 while a wait is linked
/// (sched_park.velt `tellsMain`, since #4540), so [`WAKE_SCAN`]'s writer ending in the delivery's
/// pause starts no scan there any more: with the queues read first ([`patch_std`]'s
/// `queues_first`) only this program reaches the window.
const SELF_SCAN: &str = r#"import { connect, listen, TcpListener } from "velt/net";

async function writer(l: TcpListener): Promise<void> {
  const s = await l.accept();
  await sleep(20);
  await s.write("x");
  s.close();
}

async function reader(port: i64): Promise<string> {
  const c = await connect(`127.0.0.1:${port}`);
  const got = await c.readString();
  c.close();
  return got;
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const port = l.port as i64;
  const w = spawn(writer(l), { worker: 2 });
  const r = spawn(reader(port), { worker: 1 });
  await w;
  await sleep(100);
  console.log(`read ${await r}`);
  l.close();
}
"#;

/// `main` on worker 0 waits for a reader pinned to worker 1, whose connection lives on that
/// worker's reactor; the writer, pinned to worker 2, answers it and ends 50 ms later.
const WAKE_SCAN: &str = r#"import { connect, listen, TcpListener } from "velt/net";

async function writer(l: TcpListener): Promise<void> {
  const s = await l.accept();
  await sleep(20);
  await s.write("x");
  s.close();
  await sleep(50);
}

async function reader(port: i64): Promise<string> {
  const c = await connect(`127.0.0.1:${port}`);
  const got = await c.readString();
  c.close();
  return got;
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const port = l.port as i64;
  const w = spawn(writer(l), { worker: 2 });
  console.log(`read ${await spawn(reader(port), { worker: 1 })}`);
  await w;
  l.close();
}
"#;

/// std_scheduler_workers' `a_task_follows_a_socket_tasks_take_turns_with` with the connection's
/// owner pinned to worker 1: a task spawned from worker 2 uses the connection next, joins worker
/// 1 (`join`) and is woken there by the answer, which the echo server on worker 3 sends 20 ms
/// after the request; it ends 50 ms after that.
const FOLLOWS: &str = r#"import { connect, listen, TcpStream } from "velt/net";
import { channel, Channel } from "velt/sync";

async function echo(ports: Channel<i64>): Promise<void> {
  const l = await listen("127.0.0.1:0");
  await ports.send(l.port as i64);
  const s = await l.accept();
  for (let i = 0; i < 2; i++) {
    const got = await s.readString();
    if (i == 1) {
      await sleep(20);
    }
    await s.write(`${got}!`);
  }
  s.close();
  l.close();
  await sleep(50);
}

async function user(c: TcpStream): Promise<string> {
  await c.write("b");
  const got = await c.readString();
  c.close();
  return got;
}

async function starter(c: TcpStream): Promise<string> {
  return await spawn(user(c));
}

async function owner(port: i64): Promise<string> {
  const c = await connect(`127.0.0.1:${port}`);
  await c.write("a");
  const a = await c.readString();
  const b = await spawn(starter(c), { worker: 2 });
  return `${a} ${b}`;
}

async function main() {
  const ports = channel<i64>();
  const server = spawn(echo(ports), { worker: 3 });
  const port = (await ports.receive()) ?? 0;
  console.log(await spawn(owner(port), { worker: 1 }));
  await server;
}
"#;

/// A reader pinned to worker 1 waits 30 ms for its connection to be readable, which it never is:
/// worker 1 expires the wait on its way to park, and then only looks at its reactor (the task is
/// queued). The holder, pinned to worker 2, ends 250 ms after the reader started waiting and
/// hands the other end to `main`, which closes it after the reader is done.
const DEADLINE: &str = r#"import { connect, listen, TcpListener, TcpStream } from "velt/net";
import { channel, Channel } from "velt/sync";

async function holder(l: TcpListener, ready: Channel<i64>): Promise<TcpStream> {
  const s = await l.accept();
  await ready.receive();
  await sleep(250);
  // Open until the reader is done: its close would make the connection readable.
  return s;
}

async function reader(port: i64, ready: Channel<i64>): Promise<string> {
  const c = await connect(`127.0.0.1:${port}`);
  // Nothing to read: the next wait for input waits (a connected socket is taken as readable).
  c.tryRead(new Uint8Array(8));
  await ready.send(1);
  const r = await c.readableWithin(30);
  c.close();
  return `readable ${r}`;
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const port = l.port as i64;
  const ready = channel<i64>(1);
  const h = spawn(holder(l, ready), { worker: 2 });
  console.log(await spawn(reader(port, ready), { worker: 1 }));
  (await h).close();
  l.close();
}
"#;

/// A task pinned to worker 1 sleeps 50 ms: its own timer wakes worker 1, which then runs it.
/// A task pinned to worker 3 spins 100 ms and ends, which makes worker 0 scan while worker 1 is
/// between its wake and the sleeper's queueing.
const SLEEPER: &str = r#"async function sleeper(): Promise<string> {
  await sleep(50);
  return "slept";
}

async function trigger(): Promise<void> {
  const until = Date.now() + 100;
  while (Date.now() < until) {}
}

async function main() {
  const tr = spawn(trigger(), { worker: 3 });
  console.log(await spawn(sleeper(), { worker: 1 }));
  await tr;
}
"#;

/// A task that ends last on another worker gives the executor's reference to its block back
/// before it counts itself no longer live (sched_run_done.velt `finish`): once that count says no task
/// is live, worker 0 may end the program, and a block freed after that counts as leaked
/// (`VELT_RC_STATS`; #2825's `close_now` golden, 8 blocks allocated and 7 freed). A copy of std
/// pauses 300 ms after the count on another worker; a second copy gives the reference back only
/// once the program's end has frozen the block counts (heap_check.velt `blockEnd` marks that), and
/// must show the leak. A pause there instead let a loaded machine end the program after the
/// reference was back, with no leak to see. Three runs each; a run of the second copy whose counts
/// were not frozen within ten seconds says so and is not judged.
#[test]
fn a_task_ending_last_on_another_worker_frees_its_block_first() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let counted = "    wk.releaseHere(k);\n    if (mk.liveDown(g, e) === 1 && e !== g) {\n      // The last live task: worker 0 may wait for that in `schedFinish`.\n      wk.unpark(g);\n    }\n";
    let pause = "    if (e !== g) {\n      pause(300);\n    }\n";
    let until_finished = "    if (e !== g) {\n      untilFinished();\n    }\n";
    let clock = "(performance.now() * 1000000.0) as u64";
    for released_first in [true, false] {
        let std_dir = dir.path().join(format!("std_{released_first}"));
        copy_dir(&manifest().join("../../std"), &std_dir);
        let mut run = read_std(&std_dir, "lang/hooks/sched_run_done.velt");
        let mut end = read_std(&std_dir, "lang/hooks/heap_check.velt");
        end.insert_str(0, ENV_OWN_IMPORT);
        patch(
            &mut end,
            "    q.freeze(s);\n",
            "    q.freeze(s);\n    ENV_OWN.or(16, \"acqrel\");\n",
        );
        let to = if released_first {
            // The end says when it came during the pause (`window::END_SEEN`).
            window::marked_pause(&mut run, clock);
            window::marked_end(&mut end);
            format!("{counted}{pause}")
        } else {
            // Given back only once the counts are frozen: whenever the OS runs it, the end counts
            // the block as not freed.
            run.insert_str(0, &format!("{ENV_OWN_IMPORT}{WRITE_IMPORT}"));
            run.push_str(&UNTIL_FINISHED.replace("now()", clock));
            format!(
                "{}{until_finished}    wk.releaseHere(k);\n",
                counted.replacen("    wk.releaseHere(k);\n", "", 1)
            )
        };
        patch(&mut run, counted, &to);
        std::fs::write(std_dir.join("lang/hooks/sched_run_done.velt"), run).unwrap();
        std::fs::write(std_dir.join("lang/hooks/heap_check.velt"), end).unwrap();
        let batch = || {
            std_runs_with(
                &format!("last_task_{released_first}"),
                LAST_TASK,
                Some(&std_dir),
                &[("4", "0"); 3],
                &[("VELT_RC_STATS", "1"), ("VELT_RESCUE", "0")],
            )
        };
        let mut runs = batch();
        if released_first {
            // One run at least whose end came during the pause; more batches until one does.
            window::until_seen("last task", window::END_SEEN, &mut runs, batch);
        }
        let staged: Vec<&String> = (runs.iter())
            .filter(|r| !r.contains("last task not staged:"))
            .collect();
        assert!(!staged.is_empty(), "no run staged: {runs:#?}");
        for run in staged {
            let stats = run
                .lines()
                .find_map(|l| l.strip_prefix("rc stats:"))
                .and_then(rc_stats::balance);
            assert!(run.starts_with("Some(0) done\n"), "{run}");
            let (a, f) = stats.unwrap_or_else(|| panic!("no block counts: {run}"));
            assert_eq!(
                a == f,
                released_first,
                "blocks {a}/{f}, the reference given back first: {released_first}\n{run}"
            );
        }
    }
}

/// A started promise woken from another worker after its task ended (sched_node_wake.velt `give`,
/// which such a wake goes through): the waker wins the node's `QUEUED` flag, then pushes it on the
/// task's woken stack. A microtask that runs the node does not look at the flag, so the node can
/// finish meanwhile and the task end; the push then comes too late, and the waker gives the
/// reference back itself. [`LATE_WAKE`]'s task is `main`'s, whose end gives the woken stack back
/// twice: `mainFinish` (sched_main_end.velt) before it marks the task `DONE`, and worker 0's
/// `rootEnd` (sched_root.velt) after, for a push between the two. Only a push after `rootEnd`'s is
/// the waker's to give back. In the std copies, the channel's send wakes its receiver a second
/// time once the receiver has taken the value (a late wake any waker's holder may send), and that
/// wake waits until the node's run is over before it takes the flag, then until `rootEnd` has
/// given the stack back before it pushes. Each wait watches what it waits for, so a loaded machine
/// can't reorder them. A run that never sees it (a wait reaches its ten-second cap), or whose wake
/// finds no receiver waiting or the node queued, says so and is not judged: of [`LATE_WAKE_RUNS`]
/// runs, the staged ones are (#4663). With the waker's check the node and its task are freed (the
/// block counts balance).
#[test]
fn a_node_woken_from_another_worker_after_its_task_ended_is_freed() {
    late_wake(true);
}

/// The negative control of [`a_node_woken_from_another_worker_after_its_task_ended_is_freed`]:
/// without the waker's check the node and its task stay allocated (block counts off by two).
#[test]
fn a_late_wake_without_the_check_leaks() {
    late_wake(false);
}

/// [`LATE_WAKE`] built against a std copy whose channel sends the late wake, with the waker's check
/// (`checks`) or without: the block counts balance exactly with it.
fn late_wake(checks: bool) {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    // A wake from another worker gives its reference to the woken stack (`give`, #3487).
    let give = "export function give(n: usize): void {\n";
    let pushed = "  const task = m.ld(n + nd.N_TASK);\n  m.pushStack(task + t.T_WOKEN, n, nd.N_NEXT);\n  if (m.load32(task + t.T_STATE) === t.DONE) {\n    // Pushed too late, as in `wake`.\n";
    let late_here = "  if (t.here() !== m.ld(m.ld(n + nd.N_TASK) + t.T_HOME) && lateWake()) {\n";
    let idle = format!("{late_here}    untilIdle(n);\n  }}\n");
    let after_root =
        format!("{late_here}    untilRootEnded();\n    processWrite(2, \"{STAGED}\\n\");\n  }}\n");
    // A wake from another worker that finds the node finished (worker 1 held up past the
    // receiver's end) gives its reference back and pushes nothing (`wakeAway`).
    let finished = "    // Nothing to wake, as `wake` finds.\n    nd.release(n);\n";
    let finished_said = format!(
        "    // Nothing to wake, as `wake` finds.\n    if (lateWake()) {{\n      processWrite(2, \"{NOT_STAGED} the node had finished\\n\");\n    }}\n    nd.release(n);\n"
    );
    let checked = "    // Pushed too late, as in `wake`.\n    wn.giveBackWoken(task);\n";
    // A late wake that finds the node queued gives its reference back and pushes nothing.
    let queued = "    if ((fl & nd.QUEUED) !== 0) {\n      nd.release(n);\n";
    let queued_said = format!(
        "    if ((fl & nd.QUEUED) !== 0) {{\n{late_here}      processWrite(2, \"{NOT_STAGED} the node was queued\\n\");\n    }}\n      nd.release(n);\n"
    );
    let woken = "  if (w !== 0) {\n    wakeOwned(w);\n  }\n}\n";
    let late = format!(
        "  if (w !== 0) {{\n    const late = wakerClone(w);\n    wakeOwned(w);\n    untilTaken(b);\n    ENV_OWN.or(LATE, \"acqrel\");\n    wakeOwned(late);\n    ENV_OWN.and(~LATE, \"acqrel\");\n  }} else {{\n    processWrite(2, \"{NOT_STAGED} no receiver waited\\n\");\n  }}\n}}\n"
    );
    let root_given = "    tw.finished(k);\n  }\n  wk.release(k);\n";
    let env_own = "import { ENV_OWN } from \"velt/lang/hooks/process_statics\";\n";
    let statics = format!("{env_own}import {{ processWrite }} from \"velt/lang/hooks/process\";\n");
    let std_dir = dir.path().join(format!("std_{checks}"));
    copy_dir(&manifest().join("../../std"), &std_dir);
    let clock = "(performance.now() * 1000000.0) as u64";
    let mut node = read_std(&std_dir, "lang/hooks/sched_node_wake.velt");
    node.insert_str(0, &statics);
    node.push_str(&LATE_GIVE.replace("now()", clock));
    patch(&mut node, give, &format!("{give}{idle}"));
    patch(&mut node, pushed, &format!("{after_root}{pushed}"));
    patch(&mut node, queued, &queued_said);
    patch(&mut node, finished, &finished_said);
    if !checks {
        patch(&mut node, checked, "");
    }
    std::fs::write(std_dir.join("lang/hooks/sched_node_wake.velt"), node).unwrap();
    let mut chan = read_std(&std_dir, "sync/channel.velt");
    chan.insert_str(0, &statics);
    chan.push_str(&UNTIL_TAKEN.replace("now()", clock));
    patch(&mut chan, woken, &late);
    patch(
        &mut chan,
        "import { wakeOwned } from \"./channel_word\";",
        "import { wakeOwned, wakerClone } from \"./channel_word\";",
    );
    std::fs::write(std_dir.join("sync/channel.velt"), chan).unwrap();
    let mut root = read_std(&std_dir, "lang/hooks/sched_root.velt");
    root.insert_str(0, env_own);
    let marked = root_given.replace(
        "  wk.release",
        "  ENV_OWN.or(ROOT_ENDED, \"acqrel\");\n  wk.release",
    );
    patch(&mut root, root_given, &marked);
    root.push_str("const ROOT_ENDED: u32 = 8;\n");
    std::fs::write(std_dir.join("lang/hooks/sched_root.velt"), root).unwrap();
    let runs = std_runs_with(
        &format!("late_wake_{checks}"),
        LATE_WAKE,
        Some(&std_dir),
        &[("4", "0"); LATE_WAKE_RUNS],
        &[("VELT_RC_STATS", "1"), ("VELT_RESCUE", "0")],
    );
    for run in &runs {
        assert!(run.starts_with("Some(0) got 3\n"), "{run}");
    }
    // Only a run whose late wake reached the staged push says so ([`STAGED`]); one that didn't
    // come in the order staged (a wait reached its cap, or the wake found no receiver, or the node
    // queued or finished: a loaded machine; #4663) proves nothing, and most say why.
    let is_staged = |r: &&String| r.contains(STAGED) && !r.contains(NOT_STAGED);
    let staged: Vec<&String> = runs.iter().filter(is_staged).collect();
    for run in runs.iter().filter(|r| !is_staged(r)) {
        let why = run.lines().find(|l| l.contains(NOT_STAGED));
        let why = why.unwrap_or("its wake did not reach the staged push");
        eprintln!("late_wake({checks}): a run not judged: {why}");
    }
    assert!(
        !staged.is_empty(),
        "the late wake came in the staged order in none of {LATE_WAKE_RUNS} runs: {runs:#?}"
    );
    for run in staged {
        let stats = run
            .lines()
            .find_map(|l| l.strip_prefix("rc stats:"))
            .and_then(rc_stats::balance);
        let (a, f) = stats.unwrap_or_else(|| panic!("no block counts: {run}"));
        assert_eq!(
            a == f,
            checks,
            "blocks {a}/{f}, the waker checks: {checks}\n{run}"
        );
    }
}

/// How many times [`late_wake`] runs its program: each run whose late wake came in the staged
/// order counts.
const LATE_WAKE_RUNS: usize = 6;

/// What a run of [`LATE_WAKE`] prints on standard error when its late wake did not come in the
/// order [`late_wake`] stages.
const NOT_STAGED: &str = "late wake not staged:";

/// What a run of [`LATE_WAKE`] prints on standard error when its late wake reaches the push
/// [`late_wake`] stages (after `rootEnd`): only such a run is judged.
const STAGED: &str = "late wake staged, pushing";

/// For sched_node_wake.velt's copy ([`late_wake`]): the late wake is told by its mark (bit 4 of
/// the process static `ENV_OWN`, which only velt's own two variables use; a `give` is an export,
/// which can't use module state). It takes the flag once the node's run is over (`QUEUED` clear),
/// and pushes once worker 0's `rootEnd` has given the woken stack back (bit 8).
const LATE_GIVE: &str = "
function lateWake(): bool {
  return (ENV_OWN.load(\"acquire\") & 4) !== 0;
}
function untilIdle(n: usize): void {
  const until = now() + 10000 * 1000000;
  while ((m.load32(n + nd.N_FLAGS) & nd.QUEUED) !== 0) {
    if (now() >= until) {
      processWrite(2, \"late wake not staged: the node's run went on\\n\");
      return;
    }
  }
}
function untilRootEnded(): void {
  const until = now() + 10000 * 1000000;
  while ((ENV_OWN.load(\"acquire\") & 8) === 0) {
    if (now() >= until) {
      processWrite(2, \"late wake not staged: the root task went on\\n\");
      return;
    }
  }
}
";

/// For sync/channel.velt's copy ([`late_wake`]): waits until block `b` holds no value (the receiver
/// took it); the late wake's mark ([`LATE_GIVE`]).
const UNTIL_TAKEN: &str = "
const LATE: u32 = 4;
function untilTaken(b: usize): void {
  const until = now() + 10000 * 1000000;
  while (now() < until) {
    lock(b);
    const left = count(b);
    unlock(b);
    if (left == 0) {
      return;
    }
  }
  processWrite(2, \"late wake not staged: the value stayed\\n\");
}
";

/// A started promise of `main`'s task (`receiver`) receives from a task pinned to worker 1, then
/// waits for a promise `main` resolves (its step a microtask of the task, which runs the node at
/// once), and `main` ends 50 ms later.
const LATE_WAKE: &str = r#"import { channel, Channel } from "velt/sync";

async function receiver(ch: Channel<i64>, gate: Promise<i64>): Promise<i64> {
  const got = await ch.receive();
  return (got ?? 0) + (await gate);
}

async function sender(ch: Channel<i64>): Promise<void> {
  await sleep(20);
  ch.trySend(1);
}

async function main() {
  const ch = channel<i64>(1);
  const { promise, resolve } = Promise.withResolvers<i64>();
  const r = receiver(ch, promise);
  spawn(sender(ch), { worker: 1 });
  await sleep(550);
  resolve(2);
  await sleep(50);
  console.log(`got ${await r}`);
}
"#;

/// `main` returns while a task pinned to worker 1 runs: worker 0 waits for it, the last live task.
const LAST_TASK: &str = r#"async function work(): Promise<void> {
  await yieldNow();
  console.log("done");
}

async function main() {
  spawn(work(), { worker: 1 });
}
"#;

/// File `rel` of the std copy at `std_dir`, with Unix line ends.
fn read_std(std_dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(std_dir.join(rel))
        .unwrap()
        .replace("\r\n", "\n")
}

/// Replaces `from` (which must be in `text` once) with `to`.
fn patch(text: &mut String, from: &str, to: &str) {
    assert_eq!(
        text.matches(from).count(),
        1,
        "not once in the std copy: {from:?}"
    );
    *text = text.replace(from, to);
}

/// Copies directory `from` to `to` (made), recursively.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), &dest).unwrap();
        }
    }
}

/// The module of [`a_latch_with_many_waiters_frees_its_waker_buffer_by_size`]'s std copy: the
/// latch functions (which only std may declare).
const LATCH_PROBE: &str = r#"declare function velt_sched_latch_new(): u64;
declare function velt_sched_latch_free(latch: u64);
declare function velt_sched_latch_open(latch: u64);
declare async function velt_sched_latch_wait(latch: u64): Promise<void>;

export function latchNew(): u64 {
  return velt_sched_latch_new();
}

export function latchOpen(l: u64): void {
  velt_sched_latch_open(l);
}

export function latchFree(l: u64): void {
  velt_sched_latch_free(l);
}

export async function latchWait(l: u64): Promise<void> {
  await velt_sched_latch_wait(l);
}
"#;

/// 64 tasks on worker 0 wait on one latch: each sends on `ready` and starts its wait in the same
/// poll, so all wait before `main` (woken by the last send) opens it.
const LATCH_MANY: &str = r#"import { channel, Channel } from "velt/sync";
import { latchFree, latchNew, latchOpen, latchWait } from "velt/latch_probe";

async function waiter(l: u64, ready: Channel<i64>, i: i64): Promise<i64> {
  ready.trySend(i);
  await latchWait(l);
  return i + 1;
}

async function main() {
  const l = latchNew();
  const ready = channel<i64>(64);
  const tasks: Promise<i64>[] = [];
  for (let i = 0; i < 64; i++) {
    tasks.push(spawn(waiter(l, ready, i), { worker: 0 }));
  }
  for (let i = 0; i < 64; i++) {
    await ready.receive();
  }
  latchOpen(l);
  let sum = 0;
  for (const t of tasks) sum += await t;
  latchFree(l);
  console.log(`sum ${sum}`);
}
"#;
