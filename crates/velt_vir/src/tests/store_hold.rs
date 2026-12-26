//! `xs[i] = value` writes into the array `xs` held before the value ran, and takes a share of it
//! only when the value may replace it (index_order.rs). An object literal whose parts call a
//! function replaces no variable of the caller.

use super::{lower_src, user_fn};
use crate::vir::{BinOp, Const, Operand, Program, Rvalue, Stmt};

/// `Body[]` is counted (`a` and `b` both own one).
const SRC: &str =
    "struct Vec {\n  x: f64;\n  add(o: Vec): Vec {\n    return { x: this.x + o.x };\n  }\n}\n\n\
    struct Body {\n  pos: Vec;\n  vel: Vec;\n  mass: f64;\n}\n\n\
    type Row = { a: number; b: number };\n\n\
    function twice(n: number): number {\n  return n * 2;\n}\n\n\
    function spread(bs: Body[], i: usize): void {\n  \
    bs[i] = { ...bs[i], pos: bs[i].pos.add(bs[i].vel) };\n}\n\n\
    function late(bs: Body[], i: usize): void {\n  let own = bs;\n  \
    const swap = (): f64 => {\n    own = [];\n    return 1.0;\n  };\n  \
    own[i] = { ...own[i], mass: swap() };\n}\n\n\
    function main() {\n  const v: Vec = { x: 1.0 };\n  \
    const a: Body[] = [{ pos: v, vel: v, mass: twice(1) }];\n  const b = a;\n  \
    spread(a, 0);\n  late(b, 0);\n  console.log(a === b, a[0].pos.x);\n}\n";

/// The counts `f` adds to: the word 8 bytes before a value.
fn shares(p: &Program, f: &str) -> usize {
    let stmts = user_fn(p, f).blocks.iter().flat_map(|b| &b.stmts);
    let count = |s: &&Stmt| {
        matches!(
            s,
            Stmt::Assign(
                _,
                Rvalue::Binary(BinOp::PtrAdd, _, Operand::Const(Const::Int(by), _))
            ) if by.get() == -8
        )
    };
    stmts.filter(count).count()
}

#[test]
fn a_literal_that_calls_a_function_takes_no_share_of_the_array_it_goes_into() {
    let v = lower_src(SRC);
    assert_eq!(shares(&v, "spread"), 0, "{v}");
    assert!(
        shares(&v, "late") > 0,
        "a closure in it may replace the array:\n{v}"
    );
}
