//! Edits of programs whose functions throw nothing, which lowering knows by a short reading
//! (velt_vir `can_throw/calm.rs`): what it said of them is asked again after an edit.

use super::differential::{edit, reloads, Reload};

/// Nothing in it throws, so that what can throw is never solved for it.
const QUIET: &str = "function twice(n: number): number { return n * 2; }
function next(n: number): number { return twice(n) + 1; }
class Counter { n: number = 1; step(): number { this.n += 1; return next(this.n); } }
function main() {
  const c = new Counter();
  console.log(next(1), c.step(), c.step());
}
";

#[test]
fn a_function_that_stays_quiet_reloads_warm() {
    for (from, to) in [
        ("n * 2", "n * 2 + n"),
        ("twice(n) + 1", "twice(twice(n)) - n"),
        ("n * 2", "n * 3"),
        ("this.n += 1;", "this.n += next(1);"),
    ] {
        for out in edit(QUIET, from, to) {
            assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        }
    }
}

/// Each warm version is compared with the cold one: a caller compiled for a function that throws
/// nothing may not stay as it was.
#[test]
fn a_function_that_throws_now_is_no_more_called_as_a_quiet_one() {
    let throws =
        "function over(n: number): number { if (n > 90) throw new Error(\"over\"); return n; }\n";
    let caught = QUIET.replace(
        "  console.log(next(1), c.step(), c.step());",
        "  try { console.log(next(1), c.step(), c.step()); } catch { console.log(\"caught\"); }",
    );
    // (With and without a function in the program that throws, and is called nowhere before.)
    for src in [caught.clone(), format!("{throws}{caught}")] {
        let own = src.replacen(
            "return n * 2;",
            "if (n > 3) throw new Error(\"big\"); return n * 2;",
            1,
        );
        reloads(&src, &[own, src.clone()]);
    }
    let src = format!("{throws}{caught}");
    let called = src.replacen("return n * 2;", "return over(n) * 2;", 1);
    reloads(&src, &[called.clone(), src.clone(), called]);
}
