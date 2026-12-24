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

/// What the check knows about a local is forgotten where its scope ends, whichever way control
/// leaves it (#5816): `n` loops in a row whose own locals are moved, captured by a closure that
/// assigns them, or declared by a pattern.
#[test]
fn locals_of_ended_scopes_cost_nothing() {
    let shapes = [
        "const y = [...x]; if (y.length > 3) { all.push(y); continue; } all.push(y);",
        "let y = x.length; fs.push(() => { y += 1; return y; });",
        "all.push(x);",
        "for (const [a, b] of [[1, [2]] as [number, number[]]]) { n += a; all.push(b); }",
        "switch (x.length) { case 1: { const y = [...x]; all.push(y); break; } default: { const z = [...x]; all.push(z); } }",
        "try { const y = [...x]; if (y.length > 3) { all.push(y); continue; } all.push(y); } finally { n += 1; }",
        "try { const y = [...x]; all.push(y); if (n > 9) { throw new Error(\"e\"); } } catch (e) { const z = [...x]; all.push(z); }",
    ];
    for body in shapes {
        eprintln!("{body}");
        let load = |n: usize| {
            let loops = format!("  for (const x of xs) {{ {body} }}\n").repeat(n);
            load_src(&format!(
                "function f(xs: number[][]): number {{\n  let n = 0;\n  const all: number[][] = [];\n  const fs: (() => number)[] = [];\n{loops}  return n + all.length + fs.length;\n}}\nfunction main() {{\n  console.log(f([[1]]));\n}}\n"
            ))
        };
        let steps = || [check_work().move_loop_state];
        assert_linear_counted(&[50, 200], load, ["move_loop_state"], steps, 1.5);
    }
}
