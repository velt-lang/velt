//! A function of many loops.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

/// A function of `n` loops in a row, each with a counter of its own.
fn many_loops(n: usize) -> String {
    let mut out = String::from("function f(n: number): number {\n  let s = 0;\n");
    for i in 0..n {
        out += &format!("  for (let i = 0; i < n; i++) {{ s += i * {i}; }}\n");
    }
    out + "  return s;\n}\nfunction main() {\n  console.log(f(3));\n}\n"
}

/// The move check carries through each loop only what it knows about the function's locals,
/// not an entry per local: each loop adds locals, and a state of all of them per pass over a
/// loop costs the square of the number of loops.
#[test]
fn many_loops_grow_linearly() {
    let steps = || [check_work().move_loop_state];
    let load = |n| load_src(&many_loops(n));
    assert_linear_counted(&[100, 800], load, ["move_loop_state"], steps, 1.5);
}
