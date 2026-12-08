//! `JSON.stringify` calls nested in each other's arguments (#4528): the argument is tried first,
//! to see whether its value holds a literal's own interface (`literal_iface.rs`, written as an
//! `any`), and then checked with the call, so each level checked the one inside it twice and the
//! innermost was checked 2^depth times (16 levels took 1.5 s). The trial's answer is remembered,
//! and inside a remembered trial a `JSON.stringify` call is a `string` without its argument
//! checked again, so the work is linear in the depth. A field of a literal with its own
//! interface is tried for it the same remembered way.

use super::common::programs::load_src;
use super::{check_work, serial};

/// Each shape nested `n` deep around `t` (a string): `JSON.stringify` straight in its own
/// argument, in an array, under `String(… .length)`, as a `reduce`'s start value in a
/// concatenation (the issue's shape), next to a literal with a getter (the argument written as
/// an `any` at every level), and as a field of such a literal (also tried for the literal's
/// interface).
fn shapes(n: usize) -> [(&'static str, String); 6] {
    let nest = |open: &str, close: &str| {
        format!(
            "const add = (x: number, y: number): number => x + y;\n\
             function main() {{\n  const t = \"q\";\n  console.log({}t{});\n}}\n",
            open.repeat(n),
            close.repeat(n)
        )
    };
    [
        ("plain", nest("JSON.stringify(", ")")),
        ("array", nest("JSON.stringify([", "])")),
        ("length", nest("String(JSON.stringify(", ").length)")),
        (
            "reduce",
            nest("\"s\" + [1].reduce(add, JSON.stringify(", ").length)"),
        ),
        (
            "getter",
            nest("JSON.stringify([{ get g() { return 1; } }, ", "])"),
        ),
        (
            "field",
            nest("JSON.stringify({ get g() { return 1; }, v: ", " })"),
        ),
    ]
}

/// The expressions checked for each shape at each depth of `depths`, measured in order and
/// stopping at the first depth whose slope is more than `slack` times the slope before it: a
/// doubling per level fails at a small depth instead of running for minutes, and checking the
/// levels inside again per level (quadratic) fails too.
#[test]
fn nested_stringify_arguments_are_checked_once_per_level() {
    let depths = [2, 4, 8, 16, 24];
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
            assert!(program.is_some(), "{name}: {}", loaded.render(&diags));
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
