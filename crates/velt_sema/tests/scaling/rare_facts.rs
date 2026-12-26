//! What few functions have is not asked of every expression and every read of a variable: writes that
//! may end the narrowing of a path, and the views of an `unknown` that a type predicate narrowed.

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

/// `n` functions with the statement `s`, in a program that calls them.
fn functions(n: usize, s: &str) -> String {
    let one =
        |i: usize| format!("function f{i}(a: number, u: unknown): number {{ {s} return a; }}\n");
    let used = |i: usize| format!("sum = sum + f{i}({i}, {{ kind: \"a\", n: {i} }});\n");
    let all: String = (0..n).map(one).collect();
    let calls: String = (0..n).map(used).collect();
    format!(
        "type M = {{ kind: \"a\"; n: number }} | {{ kind: \"b\" }};\n\
         function isM(x: unknown): x is M {{ return typeof x === \"object\"; }}\n\
         console.log(isM(1));\n{all}let sum = 0;\n{calls}console.log(sum);\n"
    )
}

/// What one more function with the statement `s` adds to [`CheckWork::assigning_looks`] and
/// `view_looks`. Its call is one assignment.
fn per_function(s: &str) -> [f64; 2] {
    let looks = || [check_work().assigning_looks, check_work().view_looks];
    let work = |n| counted_work(&load_src(&functions(n, s)), &looks);
    let (few, many) = (work(10), work(40));
    std::array::from_fn(|i| (many[i] - few[i]) as f64 / 30.0)
}

#[test]
fn only_assignments_are_looked_at_for_the_paths_they_write() {
    let _serial = serial();
    let [plain, _] = per_function("console.log(a + 1, a * 2, [a, a]);");
    assert_eq!(plain, 1.0, "looks for a function that assigns nothing");
    let [assigns, _] = per_function("a = a + 1; a = a * 2;");
    assert!(assigns >= 3.0, "{assigns} looks for two assignments more");
}

#[test]
fn a_view_is_looked_for_only_where_there_is_one() {
    let _serial = serial();
    // A predicate's test narrows `u`, but nothing tests a part of it.
    let [_, none] = per_function("if (isM(u)) { console.log(a, a + 1, u); }");
    assert_eq!(none, 0.0, "looks in a function without a view");
    let [_, some] = per_function("if (isM(u) && u.kind === \"a\") { console.log(a, u.n); }");
    assert!(some >= 1.0, "{some} looks in a function with a view");
}
