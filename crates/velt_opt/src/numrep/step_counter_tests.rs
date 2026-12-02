//! Tests for counters by one: loops no bound is known for, run in the reference interpreter
//! before and after the pass.

use super::super::tests::call;
use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BlockId, Callee, ExternId, Program};

/// The program's only extern.
const KEEP: &str = "keep";

/// What the loop of [`program`] does with the counter `c`.
#[derive(Clone, Copy)]
struct Shape {
    start: f64,
    op: BinOp,
    by: f64,
    /// Through a temporary, as lowering emits `c++`.
    temp: bool,
}

const UP: Shape = Shape {
    start: 0.0,
    op: BinOp::Add,
    by: 1.0,
    temp: false,
};

/// Where the program's counter is and the block its loop steps it in.
struct Parts {
    c: Local,
    body: BlockId,
    head: BlockId,
    latch: BlockId,
    exit: BlockId,
}

/// `f(n, odd)`: `c = start; for (k = 0; k < n; k++) if (k < odd) c = c op by; return c`, with
/// integer `k`; `more` adds to it.
fn program_with(s: Shape, more: impl Fn(&mut FuncBuilder, &Parts)) -> (Program, Local) {
    let mut pb = ProgramBuilder::new();
    pb.ext(KEEP, &[Ty::F64], Ty::F64, false);
    let mut fb = FuncBuilder::export("f", &[Ty::I64, Ty::I64], Ty::F64);
    let (n, odd) = (fb.param(0), fb.param(1));
    let (c, t) = (fb.local(Ty::F64), fb.local(Ty::F64));
    let (k, go, hit) = (fb.local(Ty::I64), fb.local(Ty::Bool), fb.local(Ty::Bool));
    let (entry, head, body) = (fb.block(), fb.block(), fb.block());
    let (steps, latch, exit) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, c, Rvalue::Use(float(s.start, Ty::F64)));
    fb.assign(entry, k, Rvalue::Use(super::int(0)));
    fb.goto(entry, head);
    fb.assign(head, go, bin(BinOp::Lt, copy_local(k), copy_local(n)));
    fb.branch(head, go, body, exit);
    fb.assign(body, hit, bin(BinOp::Lt, copy_local(k), copy_local(odd)));
    fb.branch(body, hit, steps, latch);
    let sum = bin(s.op, copy_local(c), float(s.by, Ty::F64));
    if s.temp {
        fb.assign(steps, t, sum);
        fb.assign(steps, c, Rvalue::Use(copy_local(t)));
    } else {
        fb.assign(steps, c, sum);
    }
    fb.goto(steps, latch);
    fb.assign(latch, k, bin(BinOp::Add, copy_local(k), super::int(1)));
    fb.goto(latch, head);
    let parts = Parts {
        c,
        body,
        head,
        latch,
        exit,
    };
    more(&mut fb, &parts);
    fb.ret(exit, copy_local(c));
    pb.add(fb.finish());
    (pb.finish(), c)
}

fn program(s: Shape) -> (Program, Local) {
    program_with(s, |_, _| {})
}

/// Runs the pass on `p`'s function: whether `c` became an integer is `replaced`, and the results
/// must be the same.
fn check((p, c): (Program, Local), replaced: bool) -> Program {
    let mut q = p.clone();
    assert_eq!(run(&mut q.funcs[0]), replaced, "{q}");
    assert_valid(&q);
    let set = (q.funcs[0].blocks.iter().flat_map(|b| &b.stmts))
        .any(|s| matches!(s, Stmt::Assign(d, _) if d.local == c));
    assert_eq!(!set, replaced, "{q}");
    for n in [0, 1, 2, 5, 9] {
        for odd in [0, 3, 100] {
            assert_eq!(call(&p, &[n, odd]), call(&q, &[n, odd]), "{n} {odd}\n{q}");
        }
    }
    q
}

#[test]
fn a_counter_up_is_an_integer() {
    check(program(UP), true);
    check(program(Shape { temp: true, ..UP }), true);
    check(program(Shape { start: -3.0, ..UP }), true);
}

#[test]
fn a_counter_down_is_an_integer() {
    let down = Shape {
        op: BinOp::Sub,
        ..UP
    };
    check(program(down), true);
    check(program(Shape { temp: true, ..down }), true);
    // `c += -1` and, from 3, through 0.
    check(
        program(Shape {
            by: -1.0,
            start: 3.0,
            ..UP
        }),
        true,
    );
}

/// Past 2^53 a double that counts by one stays there.
#[test]
fn a_counter_that_reaches_2_53_stays_there() {
    let near = TWO_53 - 3.0;
    let (p, c) = program(Shape { start: near, ..UP });
    assert_eq!(call(&p, &[9, 100]), Ok(TWO_53.to_bits()));
    assert_eq!(call(&p, &[2, 100]), Ok((TWO_53 - 1.0).to_bits()));
    check((p, c), true);
    check(
        program(Shape {
            start: TWO_53,
            ..UP
        }),
        true,
    );
    let down = Shape {
        start: -near,
        op: BinOp::Sub,
        ..UP
    };
    let (p, c) = program(down);
    assert_eq!(call(&p, &[9, 100]), Ok((-TWO_53).to_bits()));
    check((p, c), true);
    // From the other end it counts exactly.
    check(
        program(Shape {
            start: -TWO_53,
            ..UP
        }),
        true,
    );
}

#[test]
fn another_step_or_start_stays_a_double() {
    for by in [2.0, 0.5, 0.0, f64::NAN] {
        check(program(Shape { by, ..UP }), false);
    }
    for start in [0.5, -0.0, f64::NAN, f64::INFINITY, TWO_53 + 2.0] {
        check(program(Shape { start, ..UP }), false);
    }
    check(
        program(Shape {
            op: BinOp::Mul,
            ..UP
        }),
        false,
    );
}

#[test]
fn a_counter_taken_from_one_stays_a_double() {
    // `c = 1 - c` is no step, whichever way the counter goes otherwise.
    for op in [BinOp::Add, BinOp::Sub] {
        let turned = |fb: &mut FuncBuilder, p: &Parts| {
            let rv = bin(BinOp::Sub, float(1.0, Ty::F64), copy_local(p.c));
            fb.assign(p.body, p.c, rv);
        };
        check(program_with(Shape { op, ..UP }, turned), false);
    }
}

#[test]
fn a_counter_moved_both_ways_stays_a_double() {
    // Past 2^53 the steps up are lost and the ones down are not.
    let both = |fb: &mut FuncBuilder, p: &Parts| {
        let back = bin(BinOp::Sub, copy_local(p.c), float(1.0, Ty::F64));
        fb.assign(p.body, p.c, back);
    };
    check(program_with(UP, both), false);
}

#[test]
fn a_counter_set_again_is_an_integer() {
    let again = |fb: &mut FuncBuilder, p: &Parts| {
        fb.assign(p.body, p.c, Rvalue::Use(float(7.0, Ty::F64)));
    };
    check(program_with(UP, again), true);
}

#[test]
fn a_counter_set_to_another_value_stays_a_double() {
    let other = |fb: &mut FuncBuilder, p: &Parts| {
        fb.assign(p.body, p.c, Rvalue::Cast(copy_local(Local(0)), Ty::F64));
    };
    check(program_with(UP, other), false);
}

/// A read in the loop would convert and clamp on every iteration.
#[test]
fn a_counter_read_in_its_loop_stays_a_double() {
    let reads = |fb: &mut FuncBuilder, p: &Parts| {
        let x = fb.local(Ty::F64);
        fb.assign(
            p.body,
            x,
            bin(BinOp::Mul, copy_local(p.c), float(2.0, Ty::F64)),
        );
    };
    check(program_with(UP, reads), false);
}

/// The same for a call's argument.
#[test]
fn a_counter_passed_to_a_call_in_its_loop_stays_a_double() {
    let calls = |fb: &mut FuncBuilder, p: &Parts| {
        let (x, after) = (fb.local(Ty::F64), fb.block());
        let keep = Callee::Extern(ExternId(0));
        let args = vec![copy_local(p.c)];
        let next = fb.call(after, keep, args, Some(x));
        fb.goto(next, p.head);
        fb.goto(p.latch, after);
    };
    check(program_with(UP, calls), false);
}

/// `x = c++`: the temporary of the step is read by another statement too.
#[test]
fn a_counter_whose_sum_is_read_stays_a_double() {
    let reads = |fb: &mut FuncBuilder, p: &Parts| {
        let (t, x) = (fb.local(Ty::F64), fb.local(Ty::F64));
        let sum = bin(BinOp::Add, copy_local(p.c), float(1.0, Ty::F64));
        fb.assign(p.body, t, sum);
        fb.assign(p.body, p.c, Rvalue::Use(copy_local(t)));
        fb.assign(p.body, x, Rvalue::Use(copy_local(t)));
    };
    check(program_with(UP, reads), false);
}

/// `t = c + 1; c = 0; c = t`: the sum is of the counter before.
#[test]
fn a_counter_set_between_a_sum_and_its_copy_stays_a_double() {
    let sets = |fb: &mut FuncBuilder, p: &Parts| {
        let t = fb.local(Ty::F64);
        let sum = bin(BinOp::Add, copy_local(p.c), float(1.0, Ty::F64));
        fb.assign(p.body, t, sum);
        fb.assign(p.body, p.c, Rvalue::Use(float(0.0, Ty::F64)));
        fb.assign(p.body, p.c, Rvalue::Use(copy_local(t)));
    };
    check(program_with(UP, sets), false);
}

/// Several reads after the loop, in statements and in the return.
#[test]
fn reads_after_the_loop_are_converted() {
    let reads = |fb: &mut FuncBuilder, p: &Parts| {
        let x = fb.local(Ty::F64);
        let twice = bin(BinOp::Add, copy_local(p.c), copy_local(p.c));
        fb.assign(p.exit, x, twice);
        fb.assign(p.exit, x, bin(BinOp::Add, copy_local(x), copy_local(p.c)));
    };
    check(program_with(UP, reads), true);
    check(
        program_with(
            Shape {
                start: TWO_53 - 1.0,
                ..UP
            },
            reads,
        ),
        true,
    );
}

/// Two counters in one loop: each is replaced, whatever the first did to the statements.
#[test]
fn two_counters_are_integers() {
    let second = |fb: &mut FuncBuilder, p: &Parts| {
        let (t, d) = (fb.local(Ty::F64), fb.local(Ty::F64));
        fb.assign(BlockId(0), d, Rvalue::Use(float(10.0, Ty::F64)));
        let sum = bin(BinOp::Add, copy_local(d), float(1.0, Ty::F64));
        fb.assign(p.body, t, sum);
        fb.assign(p.body, d, Rvalue::Use(copy_local(t)));
        fb.assign(p.exit, d, bin(BinOp::Add, copy_local(d), copy_local(p.c)));
    };
    // `d` is also set from the sum after the loop, so only `c` is one.
    check(program_with(UP, second), true);
    let apart = |fb: &mut FuncBuilder, p: &Parts| {
        let (t, d, x) = (fb.local(Ty::F64), fb.local(Ty::F64), fb.local(Ty::F64));
        fb.assign(BlockId(0), d, Rvalue::Use(float(10.0, Ty::F64)));
        let sum = bin(BinOp::Add, copy_local(d), float(1.0, Ty::F64));
        fb.assign(p.body, t, sum);
        fb.assign(p.body, d, Rvalue::Use(copy_local(t)));
        fb.assign(p.exit, x, bin(BinOp::Add, copy_local(d), copy_local(p.c)));
    };
    let q = check(program_with(Shape { temp: true, ..UP }, apart), true);
    let doubles = |s: &Stmt| matches!(s, Stmt::Assign(_, rv) if by_any_one(rv));
    let left = (q.funcs[0].blocks[..5].iter().flat_map(|b| &b.stmts)).any(doubles);
    assert!(!left, "{q}");
}

/// Many counters in one loop, stepped with and without a temporary: all are replaced at
/// once, and so is a counter one statement reads twice.
#[test]
fn many_counters_are_integers() {
    let result = std::cell::Cell::new(None);
    let many = |fb: &mut FuncBuilder, p: &Parts| {
        let mut sum = p.c;
        let mut first = None;
        for i in 0..20 {
            let (t, d, x) = (fb.local(Ty::F64), fb.local(Ty::F64), fb.local(Ty::F64));
            fb.assign(BlockId(0), d, Rvalue::Use(float(i as f64, Ty::F64)));
            let op = if i % 3 == 0 { BinOp::Sub } else { BinOp::Add };
            let step = bin(op, copy_local(d), float(1.0, Ty::F64));
            if i % 2 == 0 {
                fb.assign(p.body, t, step);
                fb.assign(p.body, d, Rvalue::Use(copy_local(t)));
            } else {
                fb.assign(p.body, d, step);
            }
            fb.assign(p.exit, x, bin(BinOp::Add, copy_local(sum), copy_local(d)));
            sum = x;
            first.get_or_insert(d);
        }
        // Two counters in one statement, and one twice.
        let (x, y) = (fb.local(Ty::F64), fb.local(Ty::F64));
        let d = first.unwrap();
        fb.assign(p.exit, x, bin(BinOp::Sub, copy_local(d), copy_local(p.c)));
        fb.assign(p.exit, y, bin(BinOp::Mul, copy_local(p.c), copy_local(p.c)));
        fb.assign(p.exit, x, bin(BinOp::Add, copy_local(x), copy_local(y)));
        let all = fb.local(Ty::F64);
        fb.assign(p.exit, all, bin(BinOp::Add, copy_local(sum), copy_local(x)));
        result.set(Some((p.exit, all)));
    };
    let (mut p, c) = program_with(UP, many);
    // The function returns what the exit computes.
    let (exit, all) = result.get().unwrap();
    p.funcs[0].blocks[exit.0 as usize].term = Terminator::Return(copy_local(all));
    let q = check((p, c), true);
    let twins = (q.funcs[0].locals.iter())
        .filter(|l| l.ty == Ty::I64)
        .count();
    assert!(twins > 20, "{q}");
    let stepped = |s: &Stmt| {
        matches!(
            s,
            Stmt::Assign(
                _,
                Rvalue::Binary(
                    BinOp::Add | BinOp::Sub,
                    _,
                    Operand::Const(Const::Float(_), _)
                )
            )
        )
    };
    let left = (q.funcs[0].blocks.iter().flat_map(|b| &b.stmts)).any(stepped);
    assert!(!left, "{q}");
}

#[test]
fn a_counter_copied_from_a_sum_of_another_block_stays_a_double() {
    // `t = c + 1` before the loop, `c = t` in its latch, where another sum of the counter has the
    // index of `t`'s in its own block.
    let apart = |fb: &mut FuncBuilder, p: &Parts| {
        let (t, w, u) = (fb.local(Ty::F64), fb.local(Ty::F64), fb.local(Ty::F64));
        let sum = || bin(BinOp::Add, copy_local(p.c), float(1.0, Ty::F64));
        fb.assign(BlockId(0), t, sum());
        fb.assign(p.latch, u, Rvalue::Use(float(2.0, Ty::F64)));
        fb.assign(p.latch, w, sum());
        fb.assign(p.latch, p.c, Rvalue::Use(copy_local(t)));
    };
    let (mut p, c) = program_with(UP, apart);
    // Without the loop's own step: `c` is set by the copy only.
    let f = &mut p.funcs[0];
    let steps = (f.blocks.iter())
        .position(|b| {
            b.stmts.len() == 1 && matches!(&b.stmts[0], Stmt::Assign(d, _) if d.local == c)
        })
        .unwrap();
    f.blocks[steps].stmts.clear();
    check((p, c), false);
}

/// Whether `rv` adds a double 1.
fn by_any_one(rv: &Rvalue) -> bool {
    matches!(rv, Rvalue::Binary(BinOp::Add, _, Operand::Const(Const::Float(x), _)) if *x == 1.0)
}

/// The counter a param: its value on entry is no start (`find` leaves params out).
#[test]
fn a_param_counter_stays_a_double() {
    let mut pb = ProgramBuilder::new();
    pb.ext(KEEP, &[Ty::F64], Ty::F64, false);
    let mut fb = FuncBuilder::export("f", &[Ty::I64, Ty::I64, Ty::F64], Ty::F64);
    let (n, c) = (fb.param(0), fb.param(2));
    let (k, go) = (fb.local(Ty::I64), fb.local(Ty::Bool));
    let (entry, head, body, exit) = (fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(entry, k, Rvalue::Use(super::int(0)));
    fb.goto(entry, head);
    fb.assign(head, go, bin(BinOp::Lt, copy_local(k), copy_local(n)));
    fb.branch(head, go, body, exit);
    fb.assign(body, c, bin(BinOp::Add, copy_local(c), float(1.0, Ty::F64)));
    fb.assign(body, k, bin(BinOp::Add, copy_local(k), super::int(1)));
    fb.goto(body, head);
    fb.ret(exit, copy_local(c));
    pb.add(fb.finish());
    let mut q = pb.finish();
    assert!(!run(&mut q.funcs[0]), "{q}");
}

/// `q = &c`: the counter can change through `q`, and be read through it.
#[test]
fn a_counter_whose_address_is_taken_stays_a_double() {
    let taken = |fb: &mut FuncBuilder, p: &Parts| {
        let q = fb.local(Ty::Ptr);
        fb.assign(BlockId(0), q, Rvalue::AddrOf(Place::local(p.c)));
        let x = fb.local(Ty::F64);
        fb.assign(p.exit, x, Rvalue::Use(copy_place(deref(q, Ty::F64))));
    };
    check(program_with(UP, taken), false);
}

/// `c = keep(c)` before the loop: a call's result is no start.
#[test]
fn a_counter_set_by_a_call_stays_a_double() {
    let called = |fb: &mut FuncBuilder, p: &Parts| {
        let keep = Callee::Extern(ExternId(0));
        let args = vec![copy_local(p.c)];
        let next = fb.call(BlockId(0), keep, args, Some(p.c));
        fb.goto(next, p.head);
    };
    check(program_with(UP, called), false);
}

/// One function of `loops` loops, each stepping its own counter, all read after them.
fn many_loops(loops: usize) -> Program {
    let mut pb = ProgramBuilder::new();
    pb.ext(KEEP, &[Ty::F64], Ty::F64, false);
    let mut fb = FuncBuilder::export("f", &[Ty::I64], Ty::F64);
    let n = fb.param(0);
    let (k, go, sum) = (fb.local(Ty::I64), fb.local(Ty::Bool), fb.local(Ty::F64));
    let entry = fb.block();
    fb.assign(entry, sum, Rvalue::Use(float(0.0, Ty::F64)));
    let mut before = entry;
    let mut counters = vec![];
    for _ in 0..loops {
        let c = fb.local(Ty::F64);
        counters.push(c);
        fb.assign(entry, c, Rvalue::Use(float(0.0, Ty::F64)));
        let (head, body, after) = (fb.block(), fb.block(), fb.block());
        fb.assign(before, k, Rvalue::Use(super::int(0)));
        fb.goto(before, head);
        fb.assign(head, go, bin(BinOp::Lt, copy_local(k), copy_local(n)));
        fb.branch(head, go, body, after);
        fb.assign(body, c, bin(BinOp::Add, copy_local(c), float(1.0, Ty::F64)));
        fb.assign(body, k, bin(BinOp::Add, copy_local(k), super::int(1)));
        fb.goto(body, head);
        before = after;
    }
    for c in counters {
        fb.assign(before, sum, bin(BinOp::Add, copy_local(sum), copy_local(c)));
    }
    fb.ret(before, copy_local(sum));
    pb.add(fb.finish());
    pb.finish()
}

/// The least of three runs of the pass on [`many_loops`].
fn time_of(loops: usize) -> std::time::Duration {
    let p = many_loops(loops);
    (0..3)
        .map(|_| {
            let mut q = p.clone();
            let start = std::time::Instant::now();
            assert!(run(&mut q.funcs[0]));
            start.elapsed()
        })
        .min()
        .unwrap()
}

/// Four times the loops take less than eight times as long: the search is near linear in them
/// (with every loop's body built as a set it was loops × blocks, sixteen times as long).
#[test]
fn many_loops_take_near_linear_time() {
    let (small, large) = (time_of(2_000), time_of(8_000));
    let bound = small * 8 + std::time::Duration::from_millis(5);
    assert!(
        large < bound,
        "{small:?} for 2,000 loops, {large:?} for 8,000"
    );
}
