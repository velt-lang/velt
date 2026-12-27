//! Long chains of operators and method calls (#7771): the parser reads one in a loop, so its
//! nesting limit doesn't count it, but the tree is as deep as the chain is long, and the checker's
//! passes recurse over it. Their stack (`sema_stack.rs`) has to hold what 0.6.0 took. The frames
//! of these tests' compiler are about as large as a plain release build's: with a stack of 64 MB
//! each of them overflows it, which ends the test program.

mod common;

use common::programs::ok_src;

const LENGTH: usize = 10_000;

fn main_of(expression: &str) -> String {
    format!("function main(): void {{ const a = 1; const s = \"x\"; console.log({expression}); }}")
}

#[test]
fn a_sum_of_ten_thousand_terms_checks() {
    ok_src(&main_of(&format!("{}1", "a + ".repeat(LENGTH))));
}

#[test]
fn ten_thousand_joined_strings_check() {
    ok_src(&main_of(&format!("{}\"\"", "s + ".repeat(LENGTH))));
}

#[test]
fn a_condition_of_ten_thousand_parts_checks() {
    ok_src(&main_of(&format!("{}true", "a > 0 && ".repeat(LENGTH))));
}

#[test]
fn ten_thousand_method_calls_in_a_chain_check() {
    ok_src(&main_of(&format!("s{}", ".trim()".repeat(LENGTH))));
}

/// Each result type is inferred from the next function's: past the stack's budget the checker
/// gives up on it with an error instead of overflowing.
#[test]
fn a_chain_of_eighteen_hundred_inferred_results_checks() {
    let functions: String = (0..1800)
        .map(|i| format!("function f{i}(x: number) {{ return f{}(x) + 1; }}\n", i + 1))
        .collect();
    ok_src(&format!(
        "{functions}function f1800(x: number) {{ return x; }}\n{}",
        main_of("f0(a)")
    ));
}
