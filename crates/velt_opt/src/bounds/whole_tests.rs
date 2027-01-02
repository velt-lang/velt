//! Unit tests for counters that are whole doubles (`whole`): permutations' start, `for (let i =
//! 0; i < n; i++) xs.push(..)` and then `for (let i = 0; i < n; i++) xs[i]`, with `i` and `n`
//! doubles (`n: number`), before `numrep` makes them integers.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BlockId, Callee, Program};

/// What changes in the shape.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// As written.
    Plain,
    /// The later loop runs while `i <= n`: for a whole `n`, its last index is the length.
    UpToN,
    /// The push loop's counter starts at 0.5: not whole, so `j < n` says nothing of the count.
    HalfStart,
    /// The later loop steps by 2.0: not a whole counter by the rule (steps of one only).
    StepTwo,
    /// The later loop's counter starts at `n - 3`: not whole (a parameter's value).
    FromN,
    /// The later loop compares `n > i` (operands swapped).
    Swapped,
    /// The push loop counts down from `n` (`j > 0`, `j -= 1`): its exit says nothing of `n`.
    Down,
    /// Both loops run to the constant 9.0 (`n` inlined), not `n`.
    ConstN,
    /// Pushes while `j < 9.0`, then checks while `i <= 9.0`: the last index is the length.
    ConstUpTo,
    /// The later loop leaves when `i >= n`: for a NaN `n` that never holds, so `!(i >= n)` is
    /// no `i < n`.
    NotAtLeast,
    /// The later loop's counter starts at -3.0: whole, but below 0, where its view is 0.
    NegStart,
    /// The later loop also tests `i < 100.0` before the check: the index's value is an interval
    /// then, and its equality with the view keeps `i + 1 <= n` in reach.
    BelowBoth,
}

/// The bound the loops compare with: `n`, or the constant 9.0.
fn bound(shape: Shape, n: velt_vir::vir::Local) -> Operand {
    match shape {
        Shape::ConstN | Shape::ConstUpTo => f(9.0),
        _ => copy_local(n),
    }
}

fn f(x: f64) -> Operand {
    Operand::Const(Const::Float(x), Ty::F64)
}

/// `main(n)`: pushes while a counter from 0 is below `n` (doubles), then checks `i` against the
/// length for `i` from 0 while `i < n`; returns 101 when a check fails, else 7.
fn program(shape: Shape) -> (Program, BlockId) {
    let mut pb = ProgramBuilder::new();
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)],
    );
    let touch = {
        let mut fb = FuncBuilder::internal("touch", &[], Ty::Unit);
        let b = fb.block();
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(fb.finish())
    };
    let mut fb = FuncBuilder::export("main", &[Ty::F64], Ty::U64);
    let n = fb.param(0);
    let (lit, xs) = (fb.local(Ty::Agg(hdr)), fb.local(Ty::Agg(hdr)));
    let [b0, head, body, grow, push, exit, h2, b2, ok, done, fail]: [BlockId; 11] =
        std::array::from_fn(|_| fb.block());
    let null = Operand::Const(Const::int(0), Ty::Ptr);
    fb.assign(
        b0,
        lit,
        Rvalue::Aggregate(hdr, vec![null, int(0, Ty::U64), int(0, Ty::U64)]),
    );
    fb.assign(b0, xs, Rvalue::Use(copy_local(lit)));
    let j = fb.local(Ty::F64);
    match shape {
        Shape::HalfStart => fb.assign(b0, j, Rvalue::Use(f(0.5))),
        Shape::Down => fb.assign(b0, j, Rvalue::Use(copy_local(n))),
        _ => fb.assign(b0, j, Rvalue::Use(f(0.0))),
    }
    // Two comparisons of a double index with the length, left unused, open the pass's gate
    // (`has_repeated_read_check`), as the element accesses of the loops would.
    for _ in 0..2 {
        let (u, l, c) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
        fb.assign(b0, u, Rvalue::Cast(copy_local(j), Ty::U64));
        fb.assign(b0, l, Rvalue::Use(copy_place(field(xs, 1))));
        fb.assign(b0, c, bin(BinOp::Lt, copy_local(u), copy_local(l)));
    }
    fb.goto(b0, head);
    // The push loop: `l = xs.1`; when it is the capacity, the grow path stores a larger capacity
    // through `&xs` and calls out; then `xs.1 = l + 1`.
    let c = fb.local(Ty::Bool);
    if shape == Shape::Down {
        fb.assign(head, c, bin(BinOp::Gt, copy_local(j), f(0.0)));
    } else {
        fb.assign(head, c, bin(BinOp::Lt, copy_local(j), bound(shape, n)));
    }
    fb.branch(head, c, body, exit);
    let (l, full) = (fb.local(Ty::U64), fb.local(Ty::Bool));
    fb.assign(body, l, Rvalue::Use(copy_place(field(xs, 1))));
    fb.assign(
        body,
        full,
        bin(BinOp::Eq, copy_local(l), copy_place(field(xs, 2))),
    );
    fb.branch(body, full, grow, push);
    let (p, cap, cap2) = (fb.local(Ty::Ptr), fb.local(Ty::U64), fb.local(Ty::U64));
    fb.assign(grow, p, Rvalue::AddrOf(Place::local(xs)));
    let cap_through = Place {
        local: p,
        proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(2)].into(),
    };
    fb.assign(grow, cap, Rvalue::Use(copy_place(cap_through.clone())));
    fb.assign(
        grow,
        cap2,
        bin(BinOp::Add, copy_local(cap), int(4, Ty::U64)),
    );
    fb.push(
        grow,
        Stmt::Assign(cap_through, Rvalue::Use(copy_local(cap2))),
    );
    let grown = fb.call(grow, Callee::Func(touch), vec![], None);
    fb.goto(grown, push);
    let (l2, j2) = (fb.local(Ty::U64), fb.local(Ty::F64));
    fb.assign(push, l2, bin(BinOp::Add, copy_local(l), int(1, Ty::U64)));
    fb.push(
        push,
        Stmt::Assign(field(xs, 1), Rvalue::Use(copy_local(l2))),
    );
    let step = if shape == Shape::Down { -1.0 } else { 1.0 };
    fb.assign(push, j2, bin(BinOp::Add, copy_local(j), f(step)));
    fb.assign(push, j, Rvalue::Use(copy_local(j2)));
    fb.goto(push, head);
    // The later loop: `i < n` (or as the shape has it), then `cast i as u64 < xs.1`.
    let i = fb.local(Ty::F64);
    if shape == Shape::NegStart {
        fb.assign(exit, i, Rvalue::Use(f(-3.0)));
    } else if shape == Shape::FromN {
        fb.assign(exit, i, bin(BinOp::Sub, copy_local(n), f(3.0)));
    } else {
        fb.assign(exit, i, Rvalue::Use(f(0.0)));
    }
    fb.goto(exit, h2);
    let c2 = fb.local(Ty::Bool);
    let test = match shape {
        Shape::UpToN => bin(BinOp::Le, copy_local(i), copy_local(n)),
        Shape::ConstUpTo => bin(BinOp::Le, copy_local(i), f(9.0)),
        Shape::NotAtLeast => bin(BinOp::Ge, copy_local(i), copy_local(n)),
        Shape::Swapped => bin(BinOp::Gt, copy_local(n), copy_local(i)),
        _ => bin(BinOp::Lt, copy_local(i), bound(shape, n)),
    };
    fb.assign(h2, c2, test);
    if shape == Shape::NotAtLeast {
        fb.branch(h2, c2, done, b2);
    } else {
        if shape == Shape::BelowBoth {
            let (mid, c3) = (fb.block(), fb.local(Ty::Bool));
            fb.branch(h2, c2, mid, done);
            fb.assign(mid, c3, bin(BinOp::Lt, copy_local(i), f(100.0)));
            fb.branch(mid, c3, b2, done);
        } else {
            fb.branch(h2, c2, b2, done);
        }
    }
    let (u, len, chk) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
    fb.assign(b2, u, Rvalue::Cast(copy_local(i), Ty::U64));
    fb.assign(b2, len, Rvalue::Use(copy_place(field(xs, 1))));
    fb.assign(b2, chk, bin(BinOp::Lt, copy_local(u), copy_local(len)));
    fb.branch(b2, chk, ok, fail);
    let i2 = fb.local(Ty::F64);
    let by = if shape == Shape::StepTwo { 2.0 } else { 1.0 };
    fb.assign(ok, i2, bin(BinOp::Add, copy_local(i), f(by)));
    fb.assign(ok, i, Rvalue::Use(copy_local(i2)));
    fb.goto(ok, h2);
    fb.ret(done, int(7, Ty::U64));
    fb.ret(fail, int(101, Ty::U64));
    pb.add(fb.finish());
    (pb.finish(), b2)
}

fn run_main(p: &Program, n: f64) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp
        .call_symbol("main", &[n.to_bits()])
        .expect("main returns")
}

/// Runs `shape` before and after the pass for counts around 0, fractional, NaN and infinite
/// ones excepted where the loops would not end; returns what the later loop's check was decided
/// to.
fn decide_and_compare(shape: Shape) -> Option<bool> {
    let (orig, check) = program(shape);
    let mut p = orig.clone();
    let aggs = p.aggs.clone();
    let main = p.funcs.len() - 1;
    run(&aggs, &mut p.funcs[main]);
    assert_valid(&p);
    for n in [
        -3.0,
        -0.5,
        0.0,
        0.5,
        1.0,
        2.5,
        5.0,
        9.0,
        f64::NAN,
        f64::NEG_INFINITY,
    ] {
        if shape == Shape::Down && n < 0.0 {
            continue;
        }
        let (a, b) = (run_main(&p, n), run_main(&orig, n));
        assert_eq!(a, b, "{shape:?}: n {n}");
    }
    match &p.funcs[main].blocks[check.0 as usize].term {
        Terminator::Branch {
            cond: Operand::Const(Const::Bool(v), _),
            ..
        } => Some(*v),
        _ => None,
    }
}

#[test]
fn a_later_loop_over_a_double_count_pushed_needs_no_check() {
    assert_eq!(decide_and_compare(Shape::Plain), Some(true));
    assert_eq!(decide_and_compare(Shape::Swapped), Some(true));
    assert_eq!(decide_and_compare(Shape::BelowBoth), Some(true));
}

#[test]
fn a_later_loop_up_to_a_double_count_keeps_the_check() {
    assert_eq!(decide_and_compare(Shape::UpToN), None);
}

#[test]
fn counters_that_are_not_whole_keep_the_check() {
    for shape in [
        Shape::HalfStart,
        Shape::StepTwo,
        Shape::FromN,
        Shape::Down,
        Shape::NegStart,
    ] {
        assert_eq!(decide_and_compare(shape), None, "{shape:?}");
    }
}

#[test]
fn loops_to_a_constant_double_need_no_check_below_it() {
    assert_eq!(decide_and_compare(Shape::ConstN), Some(true));
    assert_eq!(decide_and_compare(Shape::ConstUpTo), None);
}

#[test]
fn a_counter_not_at_least_a_double_keeps_the_check() {
    // Decided first: a wrong decision would loop for a NaN `n`, the check never failing.
    let (mut p, check) = program(Shape::NotAtLeast);
    let orig = p.clone();
    let aggs = p.aggs.clone();
    let main = p.funcs.len() - 1;
    run(&aggs, &mut p.funcs[main]);
    assert!(
        !matches!(
            p.funcs[main].blocks[check.0 as usize].term,
            Terminator::Branch {
                cond: Operand::Const(..),
                ..
            }
        ),
        "the check is kept"
    );
    for n in [-1.0, 0.0, 2.5, 9.0, f64::NAN] {
        assert_eq!(run_main(&p, n), run_main(&orig, n), "n {n}");
    }
}

#[test]
fn whole_locals_start_whole_and_step_by_one() {
    let mut fb = FuncBuilder::export("f", &[Ty::F64], Ty::Unit);
    let n = fb.param(0);
    let b = fb.block();
    let ls: Vec<_> = (0..10).map(|_| fb.local(Ty::F64)).collect();
    let [a, up, down, by_two, half, big, copy, of_n, times, twice] = ls[..] else {
        unreachable!()
    };
    fb.assign(b, a, Rvalue::Use(f(0.0)));
    fb.assign(b, up, bin(BinOp::Add, copy_local(a), f(1.0)));
    fb.assign(b, down, bin(BinOp::Sub, copy_local(up), f(1.0)));
    fb.assign(b, by_two, bin(BinOp::Add, copy_local(a), f(2.0)));
    fb.assign(b, half, Rvalue::Use(f(0.5)));
    fb.assign(b, big, Rvalue::Use(f(9007199254740992.0)));
    fb.assign(b, copy, Rvalue::Use(copy_local(down)));
    fb.assign(b, of_n, Rvalue::Use(copy_local(n)));
    fb.assign(b, times, bin(BinOp::Mul, copy_local(a), f(1.0)));
    fb.assign(b, twice, Rvalue::Use(f(0.0)));
    fb.assign(b, twice, Rvalue::Use(copy_local(n)));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let func = fb.finish();
    let whole = whole::whole_locals(&func);
    let got: Vec<bool> = ls.iter().map(|l| whole[l.0 as usize]).collect();
    assert_eq!(
        got,
        [true, true, true, false, false, false, true, false, false, false]
    );
    assert!(!whole[n.0 as usize], "a parameter holds any double");
}
