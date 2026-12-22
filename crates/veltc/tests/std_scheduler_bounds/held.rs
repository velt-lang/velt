//! The copies of std without part of the end scan's fix, held in its window: worker 1 and the
//! scan wait for each other instead of pausing (std_scheduler_bounds.rs
//! `a_scan_without_the_fix_ends_the_program_early`).

use std::path::Path;

use super::{patch, read_std, AWAKE, COUNT_FIRST, SCAN_QUEUES, SCAN_WAITS, SECOND_LOOK};

/// Patches the std copy at `std_dir` for a variant of
/// [`super::a_scan_without_the_fix_ends_the_program_early`] without part of the fix. Instead of
/// pauses, worker 1 and worker 0's scan wait for each other ([`HELD`]), so each run reaches the
/// window:
///
/// - `unguarded` (a delivery's waits counted out before the wakes, the worker still parked) and
///   `expire_first` (a timed wait counted out before its wake, on worker 1's way to park, which
///   waits for the deadline first): between the two, worker 1 holds until every other worker is
///   idle, wakes worker 0, and holds on until a scan begun after that is over ([`HELD`]'s
///   `scanAfter`);
/// - `queues_first` (the queues read before the count, the worker still parked): worker 1 holds
///   before a read's wakes until a scan has read the queues, the scan holds after them until
///   worker 1 has counted the waits out, and worker 1 holds until that scan is over;
/// - `sleep_unguarded` (a worker woken by its sleep's timer, still parked): the same, worker 1
///   holding after its reactor's wait until a scan has read its park word and queues, the scan
///   then until the sleep left the timers.
pub(super) fn patch_held(std_dir: &Path, variant: &str) {
    let mut end = read_std(std_dir, "lang/hooks/sched_end.velt");
    end.push_str(HELD);
    patch(&mut end, SECOND_LOOK, "");
    patch(
        &mut end,
        "  if (quiet(e)) {\n",
        "  SCANS_STARTED.add(1);\n  const scanned = quiet(e);\n  if (!scanned) {\n    SCANS_ENDED.add(1);\n  }\n  if (scanned) {\n    ENDING.store(true);\n",
    );
    // A worker holds the gate from raising its park word until it has looked whether it may park:
    // worker 0's scan, another's wake of worker 0 (`tellsMain`).
    let mut park = read_std(std_dir, "lang/hooks/sched_park.velt");
    let raised = "  m.store32(e + t.E_PARK, 1);\n";
    patch(&mut park, raised, &format!("  end.gateTake();\n{raised}"));
    let looked = "|| !parkable(e)) {\n";
    patch(&mut park, looked, &format!("{looked}    end.gateGive();\n"));
    let parks = "    retiring(e);\n    return;\n  }\n  if (stdUsed(\"nodeTimers\")) {\n";
    patch(
        &mut park,
        parks,
        &parks.replacen("  }\n", "  }\n  end.gateGive();\n", 1),
    );
    std::fs::write(std_dir.join("lang/hooks/sched_park.velt"), park).unwrap();
    let before = "  const before = unparks(e);\n";
    patch(
        &mut end,
        before,
        &format!("{before}  SCAN_BEFORE.store(before as u64);\n"),
    );
    let mut io = read_std(std_dir, "lang/hooks/sched_io.velt");
    if variant != "expire_first" {
        patch(&mut io, AWAKE, "");
    }
    let imports = "import * as io from \"./sched_io\";\n";
    let end_import = "import * as end from \"./sched_end\";\n";
    let counted_n = "  let n: isize = 0;\n";
    match variant {
        "unguarded" | "queues_first" => {
            let mut waiter = read_std(std_dir, "lang/hooks/sched_io_waiter.velt");
            patch(&mut waiter, imports, &format!("{imports}{end_import}"));
            if variant == "unguarded" {
                patch(
                    &mut waiter,
                    counted_n,
                    &format!("{counted_n}{COUNT_FIRST}  if (end.heldRead(m.ld32(w + W_KIND), true)) {{\n    end.scanAfter();\n  }}\n"),
                );
                patch(&mut waiter, "  waiting(-n);\n", "");
            } else {
                patch(
                    &mut waiter,
                    counted_n,
                    &format!("{counted_n}  const held = end.heldRead(m.ld32(w + W_KIND), false);\n  if (held) {{\n    end.untilQueuesRead();\n  }}\n"),
                );
                patch(
                    &mut waiter,
                    "  waiting(-n);\n}\n",
                    "  waiting(-n);\n  if (held) {\n    end.counted();\n  }\n}\n",
                );
                patch(
                    &mut end,
                    &format!("{SCAN_WAITS}{SCAN_QUEUES}"),
                    &format!(
                        "{SCAN_QUEUES}  if (!asking) {{\n    untilCounted();\n  }}\n{SCAN_WAITS}"
                    ),
                );
            }
            std::fs::write(std_dir.join("lang/hooks/sched_io_waiter.velt"), waiter).unwrap();
        }
        "expire_first" => {
            let mut wait = read_std(std_dir, "lang/hooks/sched_io_wait.velt");
            patch(&mut wait, imports, &format!("{imports}{end_import}"));
            let detached = "    const linked = detach(f);\n";
            let counted = "    if (linked) {\n      waiting(-1);\n    }\n";
            patch(&mut wait, counted, "");
            patch(
                &mut wait,
                detached,
                &format!("{detached}{counted}    if (end.onWorker1()) {{\n      end.scanAfter();\n    }}\n"),
            );
            std::fs::write(std_dir.join("lang/hooks/sched_io_wait.velt"), wait).unwrap();
            let wa = "import * as wa from \"./sched_io_waiter\";\n";
            patch(&mut io, wa, &format!("{wa}{end_import}"));
            let expire = "  let ms = wt.expire(b);\n";
            patch(&mut io, expire, &format!("  untilDue(b);\n{expire}"));
            io.push_str(UNTIL_DUE);
        }
        _ => {
            let mut sleep = read_std(std_dir, "lang/hooks/sched_sleep.velt");
            let t = "import * as t from \"./sched_task\";\n";
            patch(&mut sleep, t, &format!("{end_import}{t}"));
            let unlinked = "    unlinkPending(b, f);\n";
            patch(
                &mut sleep,
                unlinked,
                &format!("{unlinked}    if (end.onWorker1()) {{\n      end.unlinked();\n    }}\n"),
            );
            std::fs::write(std_dir.join("lang/hooks/sched_sleep.velt"), sleep).unwrap();
            let wa = "import * as wa from \"./sched_io_waiter\";\n";
            patch(&mut io, wa, &format!("{wa}{end_import}"));
            // In place of the awake store (left out above): worker 1, woken by its timer.
            let read = "  const n = r.wait(rb, timeoutMs);\n";
            patch(
                &mut io,
                read,
                &format!("{read}  if (n === 0 && b !== (IO.load(\"relaxed\") as usize) && end.heldTimer()) {{\n    end.untilQueuesRead();\n  }}\n"),
            );
            patch(
                &mut end,
                "  return waits(w);\n",
                "  if (!asking && w === t.worker(1)) {\n    untilCounted();\n  }\n  return waits(w);\n",
            );
        }
    }
    std::fs::write(std_dir.join("lang/hooks/sched_io.velt"), io).unwrap();
    std::fs::write(std_dir.join("lang/hooks/sched_end.velt"), end).unwrap();
}

/// For sched_end.velt's copy ([`patch_held`]): worker 0 counts the scans it began and the ones
/// that did not end the program; worker 1 waits (ten seconds at most, so a copy that never gets
/// there still ends) for every other worker to be idle, for a scan, or for the count.
const HELD: &str = "
const HOLD_NS: u64 = 10000 * 1000000;
export const SCANS_STARTED = new Atomic<u64>(0);
export const SCANS_ENDED = new Atomic<u64>(0);
const SCAN_GATE = new Atomic<bool>(false);
const SCAN_BEFORE = new Atomic<u64>(0);
const HOLDING = new Atomic<bool>(false);
const QUEUES_READ = new Atomic<bool>(false);
const COUNTED = new Atomic<bool>(false);
/** A scan found the end: the program ends (with the gate taken). */
const ENDING = new Atomic<bool>(false);

export function onWorker1(): bool {
  return t.exec() === t.worker(1);
}

/** Worker 1 holds on: within its time, and until a scan ended the program. */
function holding(until: u64): bool {
  return wt.now() < until && !ENDING.load();
}

/** A delivery to hold: a read's, on worker 1, with no wait linked (`idle`) if asked. */
export function heldRead(kind: u32, idle: bool): bool {
  return onWorker1() && kind === io.K_READ && (!idle || !ioWaits(t.main()));
}

/** Every worker but worker 1 idle, read as the scan reads them (worker 0 parked). */
function othersIdle(): bool {
  const n = m.load(t.worker(0) + t.E_STARTED);
  for (let i: usize = 0; i < n; i++) {
    if (i !== 1 && workerBusy(t.worker(i), 0, false)) {
      return false;
    }
  }
  return true;
}

/**
 * Taken by a worker from raising its park word until it looked whether it may park
 * (sched_park.velt `park`: worker 0's scan, another's wake of worker 0), and by worker 1 around its
 * wake of worker 0: a wake during a scan would leave that scan unable to end the program.
 */
export function gateTake(): void {
  while (SCAN_GATE.exchange(true) && !ENDING.load()) {}
}

export function gateGive(): void {
  SCAN_GATE.store(false);
}

/** A timer's wake to hold: worker 1's first with a sleep due. */
export function heldTimer(): bool {
  if (!onWorker1() || HOLDING.load()) {
    return false;
  }
  const tb = m.load(t.worker(1) + t.E_TIMERS);
  if (tb === 0 || !sl.pending(tb)) {
    return false;
  }
  // The wait may return before the deadline (its timeout in whole milliseconds): the sleep is
  // due before this worker looks at its timers again.
  const until = wt.now() + HOLD_NS;
  while (sl.nextDeadline(tb) > sl.clock() && wt.now() < until) {}
  return true;
}

/** Worker 1's sleep left the timers: in a held round, as `counted`. */
export function unlinked(): void {
  if (QUEUES_READ.load() && !COUNTED.load()) {
    counted();
  }
}

/** Once the other workers are idle, wakes worker 0, which scans; then waits for that scan. */
function scanOnce(until: u64): void {
  while (!othersIdle() && holding(until)) {}
  while (SCAN_GATE.exchange(true)) {
    if (QUEUES_READ.load() || !holding(until)) {
      // A scan holds the gate until this worker counted its waits out, or one ended the
      // program, which ends with the gate taken.
      return;
    }
  }
  const begun = SCANS_STARTED.load();
  wk.unpark(t.worker(0));
  SCAN_GATE.store(false);
  while (SCANS_ENDED.load() <= begun && !QUEUES_READ.load() && holding(until)) {}
}

/**
 * Wakes worker 0 to scan until a scan ends the program (a scan another worker's wake made look
 * again does not), or the time is up.
 */
export function scanAfter(): void {
  const until = wt.now() + HOLD_NS;
  while (holding(until)) {
    scanOnce(until);
  }
}

/** Wakes worker 0 to scan until a scan has read the workers' queues, or the time is up. */
export function untilQueuesRead(): void {
  const until = wt.now() + HOLD_NS;
  HOLDING.store(true);
  while (!QUEUES_READ.load() && holding(until)) {
    scanOnce(until);
  }
}

/**
 * In the scan, after the queues: while worker 1 holds, until it counted its waits out. Only a scan
 * that can still end the program takes the window: not one begun with worker 0 woken, one
 * another worker woke since, or one with another worker busy (worker 0 scans again later).
 */
function untilCounted(): void {
  const g = t.worker(0);
  const live =
    m.load32(g + t.E_PARK) === 1 && (unparks(g) as u64) === SCAN_BEFORE.load() && othersIdle();
  if (HOLDING.load() && live) {
    QUEUES_READ.store(true);
    const until = wt.now() + HOLD_NS;
    while (!COUNTED.load() && holding(until)) {}
  }
}

/**
 * Worker 1 counted its waits out: holds until the scan waiting for that is over (running the
 * woken task would wake `main`, which the scan would see).
 */
export function counted(): void {
  const ended = SCANS_ENDED.load();
  COUNTED.store(true);
  const until = wt.now() + HOLD_NS;
  while (SCANS_ENDED.load() === ended && holding(until)) {}
}
";

/// For sched_io.velt's copy ([`patch_held`], `expire_first`): worker 1 on its way to park waits
/// until its first timed wait's deadline has passed, so it expires that wait with its park word
/// up.
const UNTIL_DUE: &str = "
function untilDue(b: usize): void {
  const f = m.ld(b + IO_TIMERS);
  if (f === 0 || !end.onWorker1()) {
    return;
  }
  const until = wt.now() + 10000 * 1000000;
  while (wt.now() < (m.ld(f + wa.W_DEADLINE) as u64) && wt.now() < until) {}
}
";
