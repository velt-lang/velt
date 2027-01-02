//! Debug programs built by a debug compiler report captured variables' cells to the executor in
//! Velt's check, which aborts when two tasks use one (#916; std/lang/hooks/sched_cells.velt).
//! Release builds emit none of it, nor does a program that runs nothing on the executor. Any compiler's
//! debug programs tell a `with` inside a `with` of the same `Mutex`, which a release build's waits in.

mod no_window;
mod test_dir;

/// A variable assigned by a closure stored in an array: it lives in a cell.
const CELL: &str = "function main() {
  let last = \"\";
  const f = (v: string) => { last = v; };
  const fs = [f];
  fs[0](\"a\");
  console.log(last);
}
";

fn velt(dir: &test_dir::TestDir, args: &[&str]) -> std::process::Output {
    velt_src(dir, args, CELL)
}

/// [`velt`] for program `src`.
fn velt_src(dir: &test_dir::TestDir, args: &[&str], src: &str) -> std::process::Output {
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// A program that runs nothing on the executor has no task to tell apart: neither its debug nor
/// its release build reports a cell (the runtime has no cell entries).
#[test]
fn a_program_without_the_executor_reports_no_cell() {
    let dir = test_dir::TestDir::new();
    for args in [
        &["build", "main.velt", "--emit", "vir"][..],
        &["build", "--release", "main.velt", "--emit", "vir"],
    ] {
        let vir = velt(&dir, args);
        let vir = String::from_utf8_lossy(&vir.stdout);
        assert!(!vir.contains("velt_rt_cell_"), "{args:?}:\n{vir}");
        assert!(!vir.contains("schedCell"), "{args:?}:\n{vir}");
    }
}

/// [`CELL`] in a program that runs on the executor (it awaits).
const CELL_ASYNC: &str = "async function main() {
  let last = \"\";
  const f = (v: string) => { last = v; };
  const fs = [f];
  fs[0](\"a\");
  await sleep(0);
  console.log(last);
}
";

/// #2832: the check is the executor in Velt's (std/lang/hooks/sched_cells.velt), keyed by its
/// task ids: debug builds of a program that runs on it call its hooks, release builds don't. A
/// program that runs nothing on it doesn't load the executor (#2649 P3(a)) and reports nothing
/// ([`a_program_without_the_executor_reports_no_cell`]).
#[test]
fn debug_builds_under_std_report_cells_to_std() {
    let dir = test_dir::TestDir::new();
    let debug = velt_src(&dir, &["build", "main.velt", "--emit", "vir"], CELL_ASYNC);
    let debug = String::from_utf8_lossy(&debug.stdout);
    let checked = cfg!(debug_assertions);
    for hook in ["schedCellNew", "schedCellUse", "schedCellFree"] {
        assert_eq!(debug.contains(hook), checked, "{hook}:\n{debug}");
    }
    assert!(!debug.contains("velt_rt_cell_"), "{debug}");
    let release = velt_src(
        &dir,
        &["build", "--release", "main.velt", "--emit", "vir"],
        CELL_ASYNC,
    );
    let release = String::from_utf8_lossy(&release.stdout);
    assert!(!release.contains("schedCell"), "{release}");
    assert!(!release.contains("velt_rt_cell_"), "{release}");
}

#[test]
fn a_cell_used_by_one_task_runs() {
    let dir = test_dir::TestDir::new();
    let out = velt(&dir, &["run", "main.velt"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a\n");
}

/// #2737: a closure stored in module state and called from tasks on several workers shares its
/// cell with the task that stored it; the module lock orders their uses, so the check lets it be.
const MODULE_STATE: &str = "const H: (() => void)[] = [];

function register(): () => number {
  let hits = 0;
  H.push(() => {
    hits += 1;
  });
  return () => hits;
}

async function worker(n: number): Promise<void> {
  for (let i = 0; i < n; i++) {
    H[0]();
    await sleep(0);
  }
}

async function main() {
  const read = register();
  const ts: Promise<void>[] = [];
  for (let t = 0; t < 8; t++) {
    ts.push(spawn(worker(80)));
  }
  await Promise.all(ts);
  console.log(`hits ${read()}`);
}
";

#[test]
fn a_closure_in_module_state_called_from_several_tasks_runs() {
    // The check knows the module lock (sched_module.velt `held`, #2832).
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), MODULE_STATE).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .env("VELT_THREADS", "4")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "hits 640\n",
        "{stderr}"
    );
}

/// A `with` in a `with` of the same `Mutex`, after some of others, one in another five deep, one that throws
/// and one of a second thread's, which wait for nothing or for an other's.
const WITHIN: &str = "class C { n = 0; }
function add(m: shared<Mutex<C>>): number { return m.with((c) => ++c.n); }
function deep(ms: shared<Mutex<C>>[], i: number): number {
  return i === ms.length ? 0 : ms[i].with((c) => { c.n++; return c.n + deep(ms, i + 1); });
}
async function main() {
  const a = shared(new Mutex(new C()));
  const b = shared(new Mutex(new C()));
  console.log(a.with((c) => c.n + add(b) + add(b)), add(a));
  const ms: shared<Mutex<C>>[] = [];
  for (let i = 0; i < 6; i++) { ms.push(shared(new Mutex(new C()))); }
  console.log(deep(ms, 0), deep(ms, 0));
  try { a.with((c) => { if (c.n > 0) { throw new Error(`n ${c.n}`); } }); } catch (e) { console.log((e as Error).message); }
  const t = spawn(async () => { let n = 0; for (let i = 0; i < 2000; i++) { n = add(a); } return n; });
  for (let i = 0; i < 2000; i++) { add(a); }
  await t;
  console.log(add(a));
  console.log(a.with((c) => c.n + add(a)));
  console.log(\"not reached\");
}
await main();
";

/// #8518: a debug build stops with a message where a release build, whose lock keeps no holder, waits.
#[test]
fn a_with_in_its_own_with_stops_a_debug_build() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), WITHIN).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .env("VELT_THREADS", "2")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let (said, err) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines, ["3 1", "6 12", "n 1", "4002"], "{err}");
    let message = "panic: deadlock: `with` on a `Mutex` inside its own `with` callback";
    assert!(err.contains(message), "{err}");
    assert_eq!(out.status.code(), Some(101), "{err}");
    let vir = velt_src(
        &dir,
        &["build", "--release", "main.velt", "--emit", "vir"],
        WITHIN,
    );
    let vir = String::from_utf8_lossy(&vir.stdout);
    assert!(!vir.contains("LockHeld"), "{vir}");
}

/// Copies directory `from` into `to` (made), recursively.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Runs std test file `src` from a copy of std (as `lang/hooks/<name>.test.velt`) with `threads`
/// workers: the runner's exit code, and its output (stdout, then stderr). The runner runs each
/// test in a process of its own and reports how it ended.
fn std_white_box(name: &str, src: &str, threads: &str) -> (Option<i32>, String) {
    let dir = test_dir::TestDir::new();
    let std_copy = dir.path().join("std");
    copy_tree(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std_copy,
    );
    let test = std_copy.join(format!("lang/hooks/{name}.test.velt"));
    std::fs::write(&test, src).unwrap();
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("test")
        .arg(&test)
        .current_dir(dir.path())
        .env("VELT_STD", &std_copy)
        .env("VELT_THREADS", threads)
        .output()
        .unwrap();
    let out = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (o.status.code(), out)
}

/// The runner's line for a test that called `abort` (SIGABRT).
const ABORTED: &str = "(exit code 134)";

/// #2832: std's check (sched_cells.velt) stops a program whose second task uses a cell another
/// task owns, with the runtime's message, after what it printed. White-box, from a copy of std:
/// the executor in Velt's tasks are named by their ids (`task 1 (on worker 0)`).
#[test]
fn std_check_stops_a_second_task_using_a_cell() {
    if !cfg!(debug_assertions) || !cfg!(unix) {
        return;
    }
    let src = r#"import { describe, it } from "velt/test";
import { schedCellNew, schedCellUse } from "./sched_cells";

describe("the cell check", () => {
  it("stops a second task using a cell", async () => {
    const c: usize = 0x5000;
    // The task making the cell owns it (no use claims it).
    await spawn((async () => {
      schedCellNew(c, "läst");
    })());
    console.log("before the second task");
    await spawn((async () => {
      schedCellUse(c);
    })());
    console.log("not reached");
  });
});
"#;
    for threads in ["1", "4"] {
        let (code, out) = std_white_box("cells_two_tasks", src, threads);
        assert_eq!(code, Some(1), "T{threads}: {out}");
        assert!(out.contains(ABORTED), "T{threads}: {out}");
        assert!(
            out.contains("before the second task\n"),
            "T{threads}: {out}"
        );
        assert!(!out.contains("not reached"), "T{threads}: {out}");
        for part in [
            "velt debug-cells: captured variable `läst` was used by two tasks: it belongs to task ",
            "(on worker ",
            "), and task ",
            "used it too. A closure that assigns a variable it captured was shared with another \
             task or HTTP request instead of copied",
        ] {
            assert!(out.contains(part), "T{threads}: {part:?} not in {out}");
        }
    }
}

/// As [`std_check_stops_an_unlocked_use_of_a_guarded_cell`], for the code of a foreign loop, which is
/// no task: a use with the module lock is right, also of a cell a task has, one without it stops.
#[test]
fn std_check_stops_an_unlocked_use_by_a_foreign_loop() {
    if !cfg!(debug_assertions) || !cfg!(unix) {
        return;
    }
    let src = r#"import { describe, it } from "velt/test";
import { ForeignLoop, ForeignLoopWake } from "velt/task";
import { cellNew, cellUse, schedCellUse } from "./sched_cells";

let seen = 0;

describe("the cell check", () => {
  it("stops a foreign loop's unlocked use of a guarded cell", async () => {
    await ForeignLoop.run(() => {
      const c: usize = 0x6000;
      cellNew(c, "hits", 7);
      console.log("a task's", cellUse(c, 0, false));
      seen++;
      schedCellUse(c);
      console.log("guarded", cellUse(c, 0, true), cellUse(c, 0, false) !== 0);
      cellNew(c, "hits", 7);
      cellUse(c, 8, true);
      schedCellUse(c);
      console.log("with the lock");
      ForeignLoop.runReady();
      cellUse(c, 0, true);
      console.log("asked without it", cellUse(c, 0, false) !== 0);
    }, ForeignLoopWake.none());
  });
});
"#;
    for threads in ["1", "4"] {
        let (code, out) = std_white_box("cells_foreign_loop", src, threads);
        assert_eq!(code, Some(0), "T{threads}: {out}");
        for part in [
            "a task's 0\n",
            "guarded 0 true\n",
            "with the lock\n",
            "asked without it true\n",
        ] {
            assert!(out.contains(part), "T{threads}: {part:?} not in {out}");
        }
    }
}

/// #2832: a cell guarded by a use under the module lock stops a task that uses it without the
/// lock (see [`std_check_stops_a_second_task_using_a_cell`] for why white-box).
#[test]
fn std_check_stops_an_unlocked_use_of_a_guarded_cell() {
    if !cfg!(debug_assertions) || !cfg!(unix) {
        return;
    }
    let src = r#"import { describe, it } from "velt/test";
import { cellNew, cellUse, schedCellUse } from "./sched_cells";

describe("the cell check", () => {
  it("stops an unlocked use of a guarded cell", async () => {
    const c: usize = 0x6000;
    cellNew(c, "hits", 7);
    // A second task's use under the module lock guards it.
    cellUse(c, 8, true);
    console.log("guarded");
    await spawn((async () => {
      schedCellUse(c);
    })());
    console.log("not reached");
  });
});
"#;
    for threads in ["1", "4"] {
        let (code, out) = std_white_box("cells_unlocked", src, threads);
        assert_eq!(code, Some(1), "T{threads}: {out}");
        assert!(out.contains(ABORTED), "T{threads}: {out}");
        // The guarded rule's message, not the two-task one.
        assert!(!out.contains("was used by two tasks"), "T{threads}: {out}");
        assert!(out.contains("guarded\n"), "T{threads}: {out}");
        assert!(!out.contains("not reached"), "T{threads}: {out}");
        for part in [
            "velt debug-cells: captured variable `hits` is shared through module state, and task ",
            ") used it without the module lock",
        ] {
            assert!(out.contains(part), "T{threads}: {part:?} not in {out}");
        }
    }
}
