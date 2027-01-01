//! Module constants whose functions use the constant itself and others: each gets its type from a try of its
//! initializer. Undoing the try undid the constants it had checked too, so each of `n` in a row that use
//! themselves and the next one checked the rest of the row twice: 20 took half a minute.

use crate::common::programs::load_src;
use crate::{check_work, serial};

/// `n` constants made by `made`, whose functions call themselves and the constants `others` gives.
fn program(n: usize, others: impl Fn(usize) -> Vec<usize>) -> String {
    let constant = |i: usize| {
        let calls: String = others(i)
            .iter()
            .map(|j| format!(" + C{j}(n - 1)"))
            .collect();
        format!("const C{i} = made((n) => () => n <= 0 ? {i} : C{i}(n - 1){calls});\n")
    };
    let constants: String = (0..n).map(constant).collect();
    format!(
        "function made(f: (n: number) => () => number): (n: number) => number {{ return (n) => f(n)(); }}\n\
         {constants}function main() {{ console.log(C0(1)); }}\n"
    )
}

fn expressions(src: &str) -> u64 {
    let loaded = load_src(src);
    let start = check_work().expr_checks;
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
    check_work().expr_checks - start
}

/// The sizes stay small, for a doubling to fail at the first step instead of running for minutes.
#[test]
fn constants_in_a_row_are_checked_a_few_times_each() {
    let _serial = serial();
    let row = |n: usize| expressions(&program(n, |i| (i + 1..n.min(i + 2)).collect()));
    let per = |from: usize, to: usize| (row(to) - row(from)) / (to - from) as u64;
    let (first, later) = (per(4, 8), per(8, 12));
    assert!(later <= first + first / 4, "{first}, then {later} each");
    let longest = per(12, 200);
    assert!(longest <= first + first / 4, "{first}, then {longest} each");
}

/// Of constants that all use each other each needs the types of the rest: how often they are tried is bounded.
#[test]
fn constants_that_all_use_each_other_are_tried_so_often() {
    let _serial = serial();
    let all = |n: usize| expressions(&program(n, |i| (0..n).filter(|j| *j != i).collect()));
    // (Each has as many calls as there are constants.)
    let per = |n: usize| all(n) / (n * n) as u64;
    let (eight, sixteen) = (per(8), per(16));
    assert!(sixteen <= eight * 4, "{eight}, then {sixteen} a call");
}
