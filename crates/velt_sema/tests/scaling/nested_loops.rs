//! Loops in loops, and `finally` blocks in `finally` blocks (#5825, #5835).

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

/// `n` loops in each other whose start state changes with each pass: `acc` is moved and set.
fn loops(n: usize) -> String {
    let mut out = String::from("function f(n: number): number {\n  let acc: string[] = [];\n");
    for i in 0..n {
        out += &format!("for (const e{i} of acc.length > 0 ? acc : [\"x\"]) {{ const p{i} = acc; acc = [...p{i}, e{i}];\n");
    }
    out + &"}".repeat(n) + "\n  return acc.length;\n}\nfunction main() {\n  console.log(f(1));\n}\n"
}

/// `n` `try … finally`s, each in the `finally` of the one before.
fn finallys(n: usize) -> String {
    let mut inner = String::from("console.log(\"in\");");
    for i in 0..n {
        inner = format!("try {{ console.log(\"{i}\"); }} finally {{ {inner} }}\n");
    }
    format!("function main() {{\n{inner}}}\n")
}

/// The move check walks a loop until its state settles and a `finally` once per way into it. One
/// nested in another is reached again on each walk, in a state seen before: it is not walked
/// again, or each level would double the work.
#[test]
fn a_nested_loop_or_finally_is_not_walked_again_from_a_state_seen_before() {
    // At most the square of the depth: 9 times the passes for 3 times the levels.
    let steps = || [check_work().move_passes];
    assert_linear_counted(
        &[4, 12],
        |n| load_src(&loops(n)),
        ["loop passes"],
        steps,
        3.0,
    );
    let load = |n| load_src(&finallys(n));
    assert_linear_counted(&[4, 12], load, ["finally passes"], steps, 3.0);
}
