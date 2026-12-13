//! Nested `Promise.all` (and `allSettled`, `race`, `any`) over elements of different value types
//! (`promise_tuple.rs`, #754): a call is tried in its array form and each element on its own
//! before the tuple form checks it, so each level checked the one inside it again per try and
//! the innermost was checked 2^depth times (12 levels took 44 s). The trials are remembered
//! (`trial_memo.rs`), so the work is linear in the depth.

use super::common::programs::load_src;
use super::{check_work, serial};

/// `Promise.<method>([…, "s"])` nested `n` deep around a `Promise<number>`.
fn nested(method: &str, n: usize) -> String {
    let mut e = "num()".to_string();
    for i in 0..n {
        e = format!("Promise.{method}([{e}, \"s{i}\"])");
    }
    format!(
        "async function num(): Promise<number> {{\n  return 1;\n}}\n\
         async function main() {{\n  const r = await {e};\n  console.log(r);\n}}\n\
         main();\n"
    )
}

/// The expressions checked for each method at each depth of `depths`, measured in order and
/// stopping at the first depth whose slope is more than `slack` times the slope before it: a
/// doubling per level fails at a small depth instead of running for minutes.
#[test]
fn nested_promise_tuples_are_tried_once_per_level() {
    let depths = [2, 4, 8, 16, 32];
    let slack = 1.5;
    let _serial = serial();
    for method in ["all", "allSettled", "race", "any"] {
        let mut checks: Vec<u64> = vec![];
        for (i, &n) in depths.iter().enumerate() {
            let loaded = load_src(&nested(method, n));
            let start = check_work().expr_checks;
            let (program, diags) = loaded.check();
            let c = check_work().expr_checks - start;
            assert!(program.is_some(), "{method}: {}", loaded.render(&diags));
            eprintln!("{method}, depth {n:>2}: {c} expressions checked");
            checks.push(c);
            if i < 2 {
                continue;
            }
            let slope = |a: usize, b: usize| {
                (checks[b] as f64 - checks[a] as f64) / (depths[b] - depths[a]) as f64
            };
            let (before, now) = (slope(i - 2, i - 1), slope(i - 1, i));
            assert!(
                now <= slack * before,
                "{method}: expressions checked per level grew from {before:.0} (depth {} to {}) \
                 to {now:.0} (depth {} to {n})",
                depths[i - 2],
                depths[i - 1],
                depths[i - 1],
            );
        }
    }
}
