//! A function taken out of an `any` as its own type is called without a box for each argument and
//! for the result, also in a program where a method that throws is held as `any` (#5958). Such a
//! method makes a call through any function type throw, so the type asked for is no longer the
//! function's own; the call went through `any` then, about five times as slow.
//!
//! What such a call costs is counted in blocks (`VELT_RC_STATS`): with a box for each number, a
//! thousand calls more are thousands of blocks more. What it gives is
//! `tests/golden/lang/any_fn_same_type.velt`.

mod no_window;
mod rc_stats;
mod test_dir;

/// The blocks a program allocates that calls `held` `calls` times, and what it prints.
fn blocks(calls: u32, held: &str) -> (u64, String) {
    let src = format!(
        "class Counter {{
  n: number = 0;
  put(v: number): void {{
    if (v < 0) {{
      throw new RangeError(\"below 0\");
    }}
    this.n = v;
  }}
}}
const counter: any = new Counter();
counter.put(3);
const held: any = {held};
const f = held as (a: number, b: number) => number;
let sum = 0;
for (let i = 0; i < {calls}; i++) {{
  sum += f(i, 2);
}}
console.log(sum);
"
    );
    run(&src)
}

fn run(src: &str) -> (u64, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .env("VELT_RC_STATS", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let report = rc_stats::last_report(&err).unwrap_or_else(|| panic!("no report: {err}"));
    let (made, freed) = rc_stats::balance(report).unwrap();
    assert_eq!(made, freed, "blocks not freed: {report}");
    (
        made,
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
    )
}

#[test]
fn a_call_makes_no_boxes() {
    let own = "(a: number, b: number): number => a * b";
    let (few, _) = blocks(10, own);
    let (many, sum) = blocks(1010, own);
    assert_eq!(sum, "1019090");
    assert!(
        many < few + 100,
        "1,000 more calls allocated {} more blocks",
        many - few
    );
}

/// The control: a function of another type is still called through `any`, with its boxes.
#[test]
fn a_function_of_another_type_is_called_through_any() {
    let other = "(a: number, b?: number): number => a * (b ?? 1)";
    let (few, _) = blocks(10, other);
    let (many, sum) = blocks(1010, other);
    assert_eq!(sum, "1019090");
    assert!(many > few + 1000, "{few} and {many} blocks");
}

/// A discarded result of a generic callback must cost no box for the
/// argument, function or result. Both calls have the same void bound.
#[test]
fn stored_callbacks_drop_their_results_without_boxing() {
    let src = r#"function each<T extends (n: number) => void>(o: { visit: T }, count: number): void {
  const visit = o.visit;
  for (let i = 0; i < count; i++) visit(i);
}
function run(count: number): number {
  let sum = 0;
  const add = (n: number) => { sum += n; };
  const countAndReturn = (n: number) => { sum += n; return sum; };
  each({ visit: add }, count);
  each({ visit: countAndReturn }, count);
  return sum;
}
console.log(run(1010));
"#;
    let (few, small) = run(&src.replace("run(1010)", "run(10)"));
    let (many, sum) = run(src);
    assert_eq!(small, "90");
    assert_eq!(sum, "1019090");
    assert!(many < few + 100, "{few} and {many} blocks");
}
