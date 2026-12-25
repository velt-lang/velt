//! Edits that change what other functions were lowered with: the program is lowered whole.

use super::*;

/// What lowering memoized of an edited function and read where it lowered callers in other
/// files: whether it runs user code (`quiet.rs`), and its state's layout when it is async. An
/// edit that changes either lowers the program whole: the callers kept would read the old.
#[test]
fn an_edit_changing_what_callers_were_lowered_with_lowers_whole() {
    let main = "import { first, work } from \"./util\";
function main() {
  const xs = [1, 2];
  console.log(first(xs));
  work().then((n) => console.log(n));
}
";
    // Each edited function is the last of its file: the edit's length moves nothing.
    let quiet = "export async function work(): Promise<number> {
  const a = 1;
  await Promise.resolve(0);
  return a;
}
export function first(xs: number[]): number { return xs[0]; }
";
    let state = "export function first(xs: number[]): number { return xs[0]; }
export async function work(): Promise<number> {
  const a = 1;
  await Promise.resolve(0);
  return a;
}
";
    let cases = [
        (
            quiet,
            "return xs[0];",
            "console.log(\"read\"); return xs[0];",
            "runs user code",
        ),
        (
            state,
            "  const a = 1;\n  await Promise.resolve(0);\n  return a;",
            "  const a = 1;\n  const b = [a];\n  await Promise.resolve(0);\n  return a + b[0];",
            "state of async",
        ),
    ];
    for (util, from, to, why) in cases {
        let mut d = Differential::start(&[("main.velt", main), ("util.velt", util)])
            .expect("the program builds");
        assert!(util.contains(from), "{from}");
        let out = d.reload(&[("util.velt", &util.replacen(from, to, 1))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        let whole = d.whole.clone().unwrap_or_default();
        assert!(whole.contains(why), "lowered whole for `{why}`? {whole:?}");
        assert!(matches!(d.reload(&[("util.velt", util)]), Reload::Warm));
    }
}

/// What an edited callee stores is read where callers in other files were lowered: the base of
/// `rows[0][idx(0)]` is held across the index's call when that call may replace it (#1527). A
/// callee that already ran user code (`note()`) and now stores lowers the program whole, and the
/// program is the cold build's (once the kept caller read without the hold).
#[test]
fn an_edit_changing_what_a_callee_stores_lowers_whole() {
    let cases = [
        (
            "import { rows, always, idx } from \"./util\";
function tick(i: number): void {
  rows[0] = [\"a\", \"b\"];
  console.log(\"tick\", i, rows[0][idx(0)]);
}
function main() { console.log(rows[1][always(0)]); tick(0); }
",
            "export const rows: string[][] = [[\"a\", \"b\"], [\"c\", \"d\"]];
export let count = 0;
export function always(i: number): number {
  rows[1] = [\"X\", \"Y\"];
  return i;
}
export function note(): void { count += 1; }
export function idx(i: number): number { note(); return i + 0; }
",
            "note(); return i + 0;",
            "note(); rows[0] = [\"L0\", \"L1\"]; return i;",
        ),
        (
            "import { cur, pick } from \"./util\";
function main() { console.log(cur[pick()]); }
",
            "export let cur: number[] = [1, 2, 3];
export let count = 0;
export function note(): void { count += 1; }
export function pick(): number { note(); return 0; }
",
            "note(); return 0;",
            "note(); cur = [4, 5, 6]; return 0;",
        ),
        (
            "import { box, peek } from \"./util\";
function main() { console.log(box.xs[peek()]); }
",
            "export class Box { xs: number[] = [1, 2]; }
export const box = new Box();
export let count = 0;
export function note(): void { count += 1; }
export function peek(): number { note(); return 0; }
",
            "note(); return 0;",
            "note(); box.xs = [4, 5]; return 0;",
        ),
    ];
    let mut reasons = vec![];
    for (main, util, from, to) in cases {
        let mut d = Differential::start(&[("main.velt", main), ("util.velt", util)])
            .expect("the program builds");
        assert!(util.contains(from), "{from}");
        // Compared with the cold build (`Differential::reload`): warm, spliced or lowered whole.
        // Without the summary, which says that the program's declarations changed (a field is
        // assigned now) and leaves the save to the cold front end: this is about the lowering.
        d.interfaces = None;
        let out = d.reload(&[("util.velt", &util.replacen(from, to, 1))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        reasons.push(d.whole.clone().unwrap_or_default());
        d.interfaces = None;
        assert!(matches!(d.reload(&[("util.velt", util)]), Reload::Warm));
    }
    // The array element's case: what `idx` stores is all that changes for lowering.
    assert!(reasons[0].contains("stores"), "{reasons:?}");
}

/// A closure that captures something more gets another environment: the splice lowers the
/// program whole (once it lowered the closure against the old environment, an internal error).
#[test]
fn an_edit_changing_a_closures_captures_lowers_whole() {
    let src = "function main() { console.log(run()); }
function run(): number {
  const a = 1;
  const b = [2, 3];
  const f = () => a;
  return f() + [5].map((x) => x + a)[0];
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &src.replace("() => a;", "() => a + b[1];"))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let whole = d.whole.clone().unwrap_or_default();
    assert!(whole.contains("captures"), "{whole:?}");
}

/// A function that only returns a CPU check is a check the build answers (cpu_checks.rs), and its
/// callers keep only the branch it takes: an edit of that function changes their code, in the
/// edited file and in others, and lowers the program whole (once the callers kept the old
/// branch and the swap changed nothing).
#[test]
fn an_edit_of_a_cpu_check_lowers_whole() {
    let main = "import { fast } from \"./util\";
function main() { if (fast()) console.log(\"fast\"); else console.log(\"slow\"); }
";
    let util = "import { u32x4 } from \"velt/simd\";
export function fast(): bool { return u32x4.hasShaArm(); }
";
    let one = "import { u32x4 } from \"velt/simd\";
function main() { if (fast()) console.log(\"fast\"); else console.log(\"slow\"); }
function fast(): bool { return u32x4.hasShaArm(); }
";
    let (from, to) = ("return u32x4.hasShaArm();", "return !u32x4.hasShaArm();");
    let cases = [
        vec![("main.velt", main), ("util.velt", util)],
        vec![("main.velt", one)],
    ];
    for files in cases {
        let mut d = Differential::start(&files).expect("the program builds");
        let (name, text) = *files.last().expect("a file");
        let out = d.reload(&[(name, &text.replace(from, to))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        let whole = d.whole.clone().unwrap_or_default();
        assert!(whole.contains("CPU check"), "{whole:?}");
        assert!(matches!(d.reload(&[(name, text)]), Reload::Warm));
    }
}

/// `velt_main`, which a splice never builds again, runs a synchronous `main` as a root task that
/// drains the scheduler when the program starts promises or tasks (entry.rs): an edit that first
/// starts one lowers the program whole (once the started promises never ran).
#[test]
fn an_edit_starting_the_first_task_lowers_whole() {
    let one = "async function work(): Promise<number> { console.log(\"w\"); return 1; }
async function unused(): Promise<number> { return await work(); }
function main() { for (let i = 0; i < 3; i++) { g(i); } console.log(\"end\"); }
function g(i: number): void { console.log(\"g\", i); }
";
    let main = "import { g } from \"./util\";
function main() { for (let i = 0; i < 3; i++) { g(i); } console.log(\"end\"); }
";
    let util = "export async function work(): Promise<number> { console.log(\"w\"); return 1; }
export async function unused(): Promise<number> { return await work(); }
export function g(i: number): void { console.log(\"g\", i); }
";
    let (from, to) = (
        "{ console.log(\"g\", i); }",
        "{ const p = work(); console.log(\"g\", i); }",
    );
    let cases = [
        vec![("main.velt", one)],
        vec![("main.velt", main), ("util.velt", util)],
    ];
    for files in cases {
        let mut d = Differential::start(&files).expect("the program builds");
        let (name, text) = *files.last().expect("a file");
        assert!(text.contains(from));
        let out = d.reload(&[(name, &text.replace(from, to))]);
        match out {
            // Refused by warm sema or lowering, or lowered whole for the tasks: the cold build.
            Reload::Refused(_) => {}
            Reload::Warm => {
                let whole = d.whole.clone().unwrap_or_default();
                assert!(whole.contains("tasks"), "{whole:?}");
            }
        }
    }
}
