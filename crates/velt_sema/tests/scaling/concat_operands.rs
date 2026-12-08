//! Nested operands of string concatenations that each take their type from the string
//! (`concat_hint.rs`, #4506): an operand is checked without an expected type and, when that
//! fails, again with `string`, so each level checked the one inside it twice and the innermost
//! was checked 2^depth times (24 levels took minutes, #4518). Each level's choice is remembered
//! and a trial doesn't check decided levels again, so the work is linear in the depth.

use super::common::programs::load_src;
use super::{check_work, serial};

/// Each shape nested `n` deep around `t` (a string holding JSON): `JSON.parse` straight in the
/// operand, in a conditional, through a generic `id`, (`error`) with an undeclared name
/// innermost, and (`mixed`) a reduce that takes its type from its arguments around an operand
/// that takes `string` (a trial that succeeds with decided operands inside it).
fn shapes(n: usize) -> [(&'static str, String); 5] {
    let nest = |open: &str, close: &str, inner: &str| {
        format!(
            "function id<T>(x: T): T {{\n  return x;\n}}\n\
             const add = (x: number, y: number): number => x + y;\n\
             function main() {{\n  const t = \"\\\"q\\\"\";\n  console.log({}{inner}{});\n}}\n",
            open.repeat(n),
            close.repeat(n)
        )
    };
    [
        ("parse", nest("\"s\" + JSON.parse(", ")", "t")),
        (
            "conditional",
            nest("\"s\" + (t.length > 0 ? JSON.parse(", ") : \"w\")", "t"),
        ),
        ("generic", nest("\"s\" + id(JSON.parse(", "))", "t")),
        ("error", nest("\"s\" + id(", ")", "nope")),
        (
            "mixed",
            nest(
                "\"s\" + [1].reduce(add, (\"m\" + JSON.parse(",
                ")).length)",
                "t",
            ),
        ),
    ]
}

/// The expressions checked for each shape at each depth of `depths`, measured in order and
/// stopping at the first depth whose slope is more than `slack` times the slope before it: a
/// doubling per level fails at a small depth instead of running for minutes, and checking the
/// levels inside again per level (quadratic) fails too.
#[test]
fn nested_concat_operands_are_tried_once_per_level() {
    let depths = [2, 4, 8, 16, 32];
    let slack = 1.5;
    let _serial = serial();
    for shape in 0..shapes(1).len() {
        let mut checks: Vec<u64> = vec![];
        for (i, &n) in depths.iter().enumerate() {
            let (name, src) = &shapes(n)[shape];
            let loaded = load_src(src);
            let start = check_work().expr_checks;
            let (program, diags) = loaded.check();
            let c = check_work().expr_checks - start;
            let errors = diags.iter().filter(|d| d.is_error()).count();
            match *name {
                "error" => assert_eq!(errors, 1, "{name}, depth {n}: {}", loaded.render(&diags)),
                _ => assert!(program.is_some(), "{name}: {}", loaded.render(&diags)),
            }
            eprintln!("{name}, depth {n:>2}: {c} expressions checked");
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
                "{name}: expressions checked per level grew from {before:.0} (depth {} to {}) \
                 to {now:.0} (depth {} to {n})",
                depths[i - 2],
                depths[i - 1],
                depths[i - 1],
            );
        }
    }
}
