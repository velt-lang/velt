//! Two decisions of the same rejection, with the first worker held in the walk until the
//! second has tried. The probe has its own stack so that the executor's other decisions do
//! not take part. Each result is one a combinator handled while it waited.

use super::{copy_dir, has_threads, manifest, patch, read_std, std_runs, test_dir};

#[test]
fn two_decisions_of_a_waiting_rejection_leave_one_reader() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let std = dir.path().join("std");
    copy_dir(&manifest().join("../../std"), &std);
    // At the list lock a listing can still be counted after its entry was decided.
    // Only the second look also has a decision in progress.
    let file = "lang/hooks/sched_node_handed.velt";
    let mut list = read_std(&std, file);
    let lock = "  const k = lock(g);\n  let n = m.ld(g + t.E_HR_HEAD);";
    let before = "  BUSY.add(1);\n  if (seq === 2) DECIDING.add(1);";
    let after = "  if (seq === 2) DECIDING.sub(1);\n  BUSY.sub(1);";
    patch(&mut list, lock, &format!("{before}\n{lock}"));
    patch(
        &mut list,
        "  return found;",
        &format!("{after}\n  return found;"),
    );
    std::fs::write(std.join(file), list).unwrap();
    let mut probe = read_std(&std, "lang/hooks/sched_handed_later.velt")
        .replace("from \"./sched_", "from \"velt/lang/hooks/sched_");
    patch(
        &mut probe,
        "  return last;",
        "  if (last !== 0) hold();\n  return last;",
    );
    patch(&mut probe, "hr.listedUpTo(", "listed(");
    patch(
        &mut probe,
        "  jn.dropLater(k);\n  wk.release(k);",
        "  dropped(k);",
    );
    probe.push_str(PROBE);
    std::fs::create_dir(std.join("zz_probe")).unwrap();
    std::fs::write(std.join("zz_probe/index.velt"), probe).unwrap();
    let runs = std_runs(
        "two_decisions",
        PROGRAM,
        Some(&std),
        &[("2", "1"), ("4", "1")],
    );
    for run in runs {
        assert_eq!(run, "Some(0) 123456\n");
    }
}

const PROGRAM: &str = r#"
import * as p from "velt/zz_probe";

async function second() {
  p.second();
}

async function main() {
  const other = spawn(second(), { worker: 1 });
  p.first();
  await other;
  console.log(p.order());
}
"#;

const PROBE: &str = r#"
const STEP = new Atomic<u32>(0);
const DROPS = new Atomic<u32>(0);

function waitFor(step: u32): void {
  const until = performance.now() + 10000;
  while (STEP.load() !== step) {
    if (performance.now() > until) panic("the other worker did not run");
    m.yieldCore();
  }
}

function hold(): void {
  if (STEP.load() < 2) {
    if (STEP.exchange(1) !== 0) panic("two readers of the same cell");
    waitFor(2);
  }
}

// The earlier rejection was still listed when we looked. Its decision comes before
// we can leave. The reader must remember to look again.
function listed(seq: usize): bool {
  if (seq === 1 && hr.listedUpTo(seq)) panic("a listing held back a report");
  if (seq === 2 && STEP.load() === 2) {
    if (!hr.listedUpTo(seq)) panic("an earlier decision is still running");
    STEP.store(3);
    waitFor(4);
    return true;
  }
  return seq === 6;
}

function put(n: usize): void {
  const c = m.alloc(C_SIZE);
  m.st(c + C_TASK, n);
  m.st(c + C_SEQ, n);
  m.pushStack(atomicAddress(LATER), c, C_NEXT);
}

function dropped(n: usize): void {
  DROPS.store(DROPS.load() * 10 + (n as u32));
  if (n === 5) atExit();
}

export function first(): void {
  hr.used();
  put(1);
  decided();
  put(2);
  decided();
  if (DROPS.load() !== 12) panic("a decision was missed");
  put(3);
  put(4);
  decided();
  if (DROPS.load() !== 1234) panic("a quiet drop ended the walk");
  // An exit requested from inside a drop must reach even a result still waiting.
  put(5);
  put(6);
  decided();
}

export function second(): void {
  waitFor(1);
  decided();
  STEP.store(2);
  waitFor(3);
  decided();
  STEP.store(4);
}

export function order(): u32 {
  return DROPS.load();
}
"#;
