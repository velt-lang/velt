//! Tasks of a program that writes through `any` and holds functions there run on every worker. A
//! function held as `any` may have properties, which are module state guarded by the module lock
//! (std/lang/hooks/sched_module.velt): only the tasks that reach them wait for each other.
//! Such a program's tasks once all stayed on the worker that started them.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use no_window::command;

mod no_window;
mod test_dir;

/// Four tasks that each wait, without an `await`, until all four run: that takes four workers at
/// once. `first` is the program's first line, `body` what each task does before.
fn together(name: &str, first: &str, body: &str) {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join(format!("{name}.velt"));
    let src = format!(
        r#"import {{ currentWorker }} from "velt/task";
{first}
const RUNNING = new Atomic<i64>(0);
const LATE = new Atomic<i64>(0);
async function part(n: i64): Promise<i64> {{
  {body}
  RUNNING.add(1);
  const from = performance.now();
  while (RUNNING.load() < 4) {{
    // Not how the test tells the two apart, only its end when they never meet.
    if (performance.now() - from > 20000) {{
      LATE.add(1);
      return -1;
    }}
  }}
  return currentWorker() as i64;
}}
async function main(): Promise<void> {{
  const work: Promise<i64>[] = [];
  for (let i: i64 = 0; i < 4; i++) {{
    work.push(spawn(part(i)));
  }}
  const workers = new Set<i64>();
  for (const w of work) {{
    workers.add(await w);
  }}
  console.log(`late ${{LATE.load()}}, workers ${{workers.size}}`);
}}
await main();
"#
    );
    std::fs::write(&file, src).unwrap();
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(&file)
        .env("VELT_THREADS", "4")
        .env("VELT_RESCUE", "0")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8_lossy(&o.stdout);
    let last = out.lines().last().unwrap_or_default();
    assert_eq!(last, "late 0, workers 4", "{name}: {out}");
}

#[test]
fn a_call_through_any_with_an_array_leaves_tasks_on_every_worker() {
    together(
        "array_argument",
        "const call: any = (to: f32[]): void => { to[0] = 2.0; };
const x: f32[] = [1.0];
call(x);
console.log(x[0]);",
        "",
    );
}

#[test]
fn a_function_with_a_property_leaves_other_tasks_on_every_worker() {
    together(
        "property",
        "function decl(): void {}
const f: any = decl;
f.x = 1;
console.log(f.x);",
        "",
    );
}

/// A task that read a property holds the module lock for the polls after: once it has, it is one
/// of those that take turns, and the others still run beside it.
#[test]
fn a_task_that_reaches_a_property_runs_beside_those_that_do_not() {
    together(
        "one_reaches",
        "function decl(): void {}
function reads(): number { const f: any = decl; return f.x as number; }
const g: any = decl;
g.x = 1;",
        "if (n === 0) { LATE.add((reads() as i64) - 1); }",
    );
}

/// A program whose tasks, `one`, leave behind something that holds a function property's value
/// (`one`'s text and what it calls), beside tasks that copy that value: built once, run 12 times
/// with 8 workers, the checking allocator and the block counters. What a finished task still
/// holds is dropped under the module lock, or a count the others change meanwhile is wrong: a
/// block used after it was freed, or never freed.
fn leaves_behind(name: &str, one: &str) {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join(format!("{name}.velt"));
    let src = format!(
        r#"function decl(): number {{ return 1; }}
class V {{ s: string[] = ["a", "b"]; p: V | null = null; }}
const s0: any = decl;
const v0 = new V();
v0.p = new V();
s0.k = v0;
async function reader(): Promise<number> {{
  let n = 0;
  for (let i = 0; i < 40000; i++) {{
    const v = (decl as any).k;
    const w = [v, v];
    n += w[1].s.length;
    if (i % 64 === 0) {{ await null; }}
  }}
  return n;
}}
{one}
async function user(): Promise<number> {{
  let n = 0;
  for (let i = 0; i < 1000; i++) {{ n += await spawn(one()); }}
  return n;
}}
async function main(): Promise<void> {{
  const ps: Promise<number>[] = [];
  for (let i = 0; i < 4; i++) {{ ps.push(spawn(user())); ps.push(spawn(reader())); }}
  let n = 0;
  for (const p of ps) {{ n += await p; }}
  console.log("done", n);
}}
await main();
"#
    );
    std::fs::write(&file, src).unwrap();
    let exe = dir.path().join(name);
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    for run in 0..12 {
        let o = command(&exe)
            .env("VELT_THREADS", "8")
            .env("VELT_DEBUG_ALLOC", "1")
            .env("VELT_RC_STATS", "1")
            .output()
            .unwrap();
        let (out, err) = (
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr),
        );
        assert!(o.status.success(), "{name}, run {run}: {}\n{err}", o.status);
        assert_eq!(out, "done 324000\n", "{name}, run {run}");
        assert!(!err.contains("debug-alloc"), "{name}, run {run}: {err}");
        let blocks = err
            .split("blocks=")
            .nth(1)
            .and_then(|b| b.split_whitespace().next());
        let (made, freed) = blocks
            .and_then(|b| b.split_once('/'))
            .expect("the counters");
        assert_eq!(made, freed, "{name}, run {run}: {err}");
    }
}

#[test]
fn a_promise_nobody_awaits_that_holds_a_property_goes_under_the_lock() {
    leaves_behind(
        "unawaited",
        "async function g(): Promise<any> { await null; const v = (decl as any).k; return [v, v]; }
async function one(): Promise<number> { for (let j = 0; j < 8; j++) { void g(); } return 1; }",
    );
}

#[test]
fn promises_waiting_for_each_other_that_hold_a_property_go_under_the_lock() {
    leaves_behind(
        "chained",
        "async function g(p: Promise<any>): Promise<any> { const v = (decl as any).k; const w = await p; return [v, w]; }
async function h(): Promise<any> { await null; return (decl as any).k; }
async function one(): Promise<number> { const p = h(); void g(p); void p.then((x) => [x, x]); return 1; }",
    );
}

#[test]
fn timers_that_hold_a_property_go_under_the_lock() {
    leaves_behind(
        "timers",
        "async function one(): Promise<number> {
  const v = (decl as any).k;
  const w = [v];
  const t = setTimeout(() => { w.push(w[0]); }, 1000);
  clearTimeout(t);
  setTimeout(() => { w.push(w[0]); }, 0);
  return 1;
}",
    );
}

#[test]
fn microtasks_that_hold_a_property_go_under_the_lock() {
    leaves_behind(
        "microtasks",
        "async function one(): Promise<number> {
  const v = (decl as any).k;
  for (let j = 0; j < 8; j++) { const w = [v]; queueMicrotask(() => { w.push(w[0]); }); }
  return 1;
}",
    );
}

/// Garbage a promise left is collected once its task is over, between two polls: a
/// `[Symbol.dispose]` that uses module state takes the module lock there, and it goes with the
/// task's end. Kept, it stopped every other task that uses module state for good.
#[test]
fn a_dispose_at_a_tasks_end_that_uses_module_state_gives_the_lock_back() {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("disposes.velt");
    let src = r#"let closed = 0;
class Ring {
  me: Ring | null = null;
  [Symbol.dispose](): void { closed += 1; }
}
function make(): void { const r = new Ring(); r.me = r; }
async function late(): Promise<void> { await null; await null; make(); }
async function one(): Promise<number> { void late(); return 1; }
async function user(): Promise<number> {
  let n = 0;
  for (let i = 0; i < 300; i++) { n += await spawn(one()); }
  return n;
}
async function main(): Promise<void> {
  const ps: Promise<number>[] = [];
  for (let i = 0; i < 8; i++) { ps.push(spawn(user())); }
  let n = 0;
  for (const p of ps) { n += await p; }
  console.log("done", n, closed);
}
await main();
"#;
    std::fs::write(&file, src).unwrap();
    let exe = dir.path().join("disposes");
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    for run in 0..12 {
        let mut child = command(&exe)
            .env("VELT_THREADS", "8")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // A watchdog, not a synchronization: a lock nobody gives back hangs the program.
        let start = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > std::time::Duration::from_secs(60) {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("run {run}: still running after a minute");
            }
            std::thread::sleep(std::time::Duration::from_millis(5)); // timing: polls the child
        }
        let o = child.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout);
        assert_eq!(out, "done 2400 2400\n", "run {run}: {}", o.status);
    }
}
