//! An error a closure throws may be caught on another task, and takes what it holds there
//! (`ownership/local_async/as_error.rs`). A generic function that hands its `v: T` to such a closure
//! passes on what can be an error, not what it is called with elsewhere: the thread check then finds
//! nothing, and the program isn't checked again. The process-wide round counter
//! (`velt_sema::check_rounds`) counts, so this file has one test.

mod common;

use common::programs::ok_src;

/// A job for another thread that awaits a promise of whatever a call through `any` throws.
const PROGRAM: &str = r#"
import { installOnWorkers } from "velt/task";
const workers = installOnWorkers({ n: 1 });
function run(job: () => Promise<number>): Promise<number> {
  return workers.spawnOn(0, (x) => job());
}
class Tool { n = 0; }
class Panel { constructor(public undo: () => void) {} }
function undoer(t: Tool): () => void {
  return () => { t.n += 1; };
}
function checked(n: number): number {
  if (n < 0) throw new RangeError("below");
  return n;
}
function call(f: any): number { return f(1) as number; }
function each<T>(v: T, f: (v: T) => void): void { f(v); }
function through<U>(v: U, f: (v: U) => void): void { each(v, f); }
const thrower = (error: Error): void => { throw error; };
async function work(t: Tool): Promise<number> {
  await null;
  USE
  return call(checked);
}
const pending = work(new Tool());
console.log(await run(async () => await pending));
"#;

/// An error that holds what changes the tool.
const STOP: &str =
    r#"class Stop extends Error { constructor(public undo: () => void) { super("stop"); } }"#;

fn program(uses: &str) -> String {
    PROGRAM.replace("USE", uses)
}

#[test]
fn an_object_a_generic_callback_gets_is_no_thrown_error() {
    let rounds = |uses: &str| {
        let before = velt_sema::check_rounds();
        ok_src(&program(uses));
        velt_sema::check_rounds() - before
    };
    let error = r#"each(new Error("x"), thrower);"#;
    let plain = rounds(error);
    for other in [
        "each(new Panel(undoer(t)), (p) => p.undo());",
        "each(undoer(t), (f) => f());",
        "each<Panel | null>(new Panel(undoer(t)), (p) => p?.undo());",
        "through(new Panel(undoer(t)), (p) => p.undo());",
        "const all = [new Panel(undoer(t))]; each(all[0], (p) => p.undo());",
    ] {
        let through = error.replace("each", "through");
        assert_eq!(rounds(&format!("{error} {other}")), plain, "{other}");
        assert_eq!(rounds(&format!("{through} {other}")), plain, "{other}");
    }
    // What can be an error still crosses with what it holds.
    for thrown in [
        "each<Error>(new Stop(undoer(t)), thrower);",
        "const s = new Stop(undoer(t)); each<Error>(s, thrower);",
        "const s: any = new Stop(undoer(t)); each<Error>(s, thrower);",
        "through<Error>(new Stop(undoer(t)), thrower);",
        "const all: Error[] = [new Stop(undoer(t))]; each(all[0], thrower);",
        "const e: (v: Error, f: (v: Error) => void) => void = each; e(new Stop(undoer(t)), thrower);",
    ] {
        // The promise rejects with an `any` here, so the run time looks at what crosses
        // (`Program::closure_changes`).
        let p = ok_src(&format!("{}{STOP}\n", program(thrown)));
        let mut all = p.closure_changes.values();
        assert!(
            all.any(|(alone, changes)| *alone && changes.iter().any(|(name, _)| name == "t")),
            "{thrown}"
        );
    }
}
