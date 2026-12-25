//! `trunc(x) == x`, `floatIndex`'s test of an index: decided where the facts say that `x` is whole
//! and never NaN, and kept where they don't (#6182).

use super::*;

/// `f(n)`: `for (k = 0.0; k < n; k += 1.0) { x = <of> * by; if (trunc(x) != x) return -1.0; }
/// return k`, with the counter or `n` for `of`.
fn program(of_n: bool, by: f64) -> Program {
    let mut pb = ProgramBuilder::new();
    pb.ext("velt_math_trunc", &[Ty::F64], Ty::F64, false);
    let mut fb = FuncBuilder::export("f", &[Ty::F64], Ty::F64);
    let n = fb.param(0);
    let (k, x, u) = (fb.local(Ty::F64), fb.local(Ty::F64), fb.local(Ty::F64));
    let (below, same, t) = (fb.local(Ty::Bool), fb.local(Ty::Bool), fb.local(Ty::F64));
    let (entry, head, body) = (fb.block(), fb.block(), fb.block());
    let (next, nan, exit) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, k, Rvalue::Use(float(0.0, Ty::F64)));
    fb.goto(entry, head);
    fb.assign(head, below, bin(BinOp::Lt, copy_local(k), copy_local(n)));
    fb.branch(head, below, body, exit);
    let of = if of_n { n } else { k };
    let product = bin(BinOp::Mul, copy_local(of), float(by, Ty::F64));
    fb.assign(body, x, product);
    let trunc = Intrinsic::Math(velt_vir::math::MathOp::Trunc);
    fb.assign(body, t, Rvalue::Intrinsic(trunc, vec![copy_local(x)]));
    fb.assign(body, same, bin(BinOp::Eq, copy_local(t), copy_local(x)));
    fb.branch(body, same, next, nan);
    let step = bin(BinOp::Add, copy_local(k), float(1.0, Ty::F64));
    fb.assign(next, u, step);
    fb.assign(next, k, Rvalue::Use(copy_local(u)));
    fb.goto(next, head);
    fb.ret(nan, float(-1.0, Ty::F64));
    fb.ret(exit, copy_local(k));
    pb.add(fb.finish());
    as_intrinsics(pb.finish())
}

fn branches(p: &Program) -> usize {
    let blocks = p.funcs[0].blocks.iter();
    blocks
        .filter(|b| matches!(b.term, Terminator::Branch { .. }))
        .count()
}

#[test]
fn a_double_that_is_never_nan_is_itself() {
    let p = program(false, 3.0);
    let q = narrowed(&p);
    assert_eq!(branches(&q), 1, "the loop's bound is the only test left");
    for n in [0.0, 5.0, 2.5, -1.0, f64::NAN] {
        let a = [f64::to_bits(n)];
        assert_eq!(call(&p, &a), call(&q, &a), "f({n})");
    }
}

#[test]
fn a_double_that_may_be_nan_keeps_its_test() {
    let p = program(true, 0.0);
    let q = narrowed(&p);
    assert_eq!(branches(&q), 2);
    // ∞ * 0 is NaN.
    for n in [3.0, f64::INFINITY] {
        let a = [f64::to_bits(n)];
        assert_eq!(call(&p, &a), call(&q, &a), "f({n})");
    }
}

#[test]
fn a_double_that_may_have_a_fraction_keeps_its_test() {
    let p = program(false, 0.5);
    let q = narrowed(&p);
    assert_eq!(branches(&q), 2);
    for n in [1.0, 2.0, 7.0] {
        let a = [f64::to_bits(n)];
        assert_eq!(call(&p, &a), call(&q, &a), "f({n})");
    }
}
