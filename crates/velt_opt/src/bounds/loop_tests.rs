//! Unit tests for an array a loop pushes to, read by a later loop over the same count (the start
//! of fannkuch-redux: `for (j = 0; j < n; j++) xs.push(..)`, then `for (i = 0; i < n; i++) xs[i]`):
//! the push loop's head relates its counter and the length, its exit puts the length at least
//! `max(n, 0)`, and the later loop's `i < n` puts `i` below it, through the push's grow path,
//! which stores into the header through its address and calls out.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BlockId, Callee, Local, Program};

/// What changes in the shape between the loops, or in the later loop.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// As written.
    Plain,
    /// The later loop run twice by a loop around it, whose head is reached from the push loop's
    /// exit: visited before the push loop settles, its widening would keep the facts out.
    Outer,
    /// After the push loop, a store of 0 into the length through the header's address.
    LengthStored,
    /// After the push loop, the header's address given to a call that empties it.
    Escaped,
    /// After the push loop, the address of a pointer holding the header's address given to a
    /// call that empties the header through it.
    EscapedTwice,
    /// The later loop runs while `i <= n`: its last index is the length.
    UpToN,
    /// The grow path stores the length too (as `capacity`): the field a store names changes.
    GrowStoresLength,
    /// Between the loops, the length copied and checked to be above 0 in each of 70 blocks (102
    /// when it is not): facts about copies no later check reads, more than a state has room for.
    ManyCopies,
    /// Both loops run to the constant 9 (`n` inlined), not `n`.
    ConstN,
    /// Pushes while `j < 9`, then checks while `i <= 9`: the last index is the length.
    ConstUpTo,
}

/// `main(n)`: pushes `n` times (when `n > 0`) to an empty array literal copied into a local,
/// then checks `i` against its length for `i` from 0 while `i < n`; returns 101 when a check
/// fails, else 7.
fn program(shape: Shape) -> (Program, BlockId) {
    let mut pb = ProgramBuilder::new();
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)],
    );
    let len_through = |p: Local| Place {
        local: p,
        proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(1)].into(),
    };
    // A call that knows nothing of the header, and one that empties the header it is given (or,
    // given the address of a pointer, the one that pointer points to).
    let touch = {
        let mut fb = FuncBuilder::internal("touch", &[], Ty::Unit);
        let b = fb.block();
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(fb.finish())
    };
    let empty = {
        let mut fb = FuncBuilder::internal("empty", &[Ty::Ptr], Ty::Unit);
        let b = fb.block();
        fb.push(
            b,
            Stmt::Assign(len_through(fb.param(0)), Rvalue::Use(int(0, Ty::U64))),
        );
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(fb.finish())
    };
    let empty_through = {
        let mut fb = FuncBuilder::internal("emptyThrough", &[Ty::Ptr], Ty::Unit);
        let b = fb.block();
        let p = fb.local(Ty::Ptr);
        fb.assign(b, p, Rvalue::Use(copy_place(deref(fb.param(0), Ty::Ptr))));
        fb.push(
            b,
            Stmt::Assign(len_through(p), Rvalue::Use(int(0, Ty::U64))),
        );
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(fb.finish())
    };
    let mut fb = FuncBuilder::export("main", &[Ty::I64], Ty::U64);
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
    let j = fb.local(Ty::I64);
    fb.assign(b0, j, Rvalue::Use(int(0, Ty::I64)));
    // Two comparisons of a signed index with the length, left unused, open the pass's gate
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
    let bound = |shape: Shape| match shape {
        Shape::ConstN | Shape::ConstUpTo => int(9, Ty::I64),
        _ => copy_local(n),
    };
    fb.assign(head, c, bin(BinOp::Lt, copy_local(j), bound(shape)));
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
    if shape == Shape::GrowStoresLength {
        fb.push(
            grow,
            Stmt::Assign(len_through(p), Rvalue::Use(copy_local(cap2))),
        );
    }
    let grown = fb.call(grow, Callee::Func(touch), vec![], None);
    fb.goto(grown, push);
    let (l2, j2) = (fb.local(Ty::U64), fb.local(Ty::I64));
    fb.assign(push, l2, bin(BinOp::Add, copy_local(l), int(1, Ty::U64)));
    fb.push(
        push,
        Stmt::Assign(field(xs, 1), Rvalue::Use(copy_local(l2))),
    );
    fb.assign(push, j2, bin(BinOp::Add, copy_local(j), int(1, Ty::I64)));
    fb.assign(push, j, Rvalue::Use(copy_local(j2)));
    fb.goto(push, head);
    // Between the loops.
    let mut after = exit;
    let q = fb.local(Ty::Ptr);
    match shape {
        Shape::LengthStored => {
            fb.assign(exit, q, Rvalue::AddrOf(Place::local(xs)));
            fb.push(
                exit,
                Stmt::Assign(len_through(q), Rvalue::Use(int(0, Ty::U64))),
            );
        }
        Shape::Escaped => {
            fb.assign(exit, q, Rvalue::AddrOf(Place::local(xs)));
            after = fb.call(exit, Callee::Func(empty), vec![copy_local(q)], None);
        }
        Shape::EscapedTwice => {
            let r = fb.local(Ty::Ptr);
            fb.assign(exit, q, Rvalue::AddrOf(Place::local(xs)));
            fb.assign(exit, r, Rvalue::AddrOf(Place::local(q)));
            after = fb.call(exit, Callee::Func(empty_through), vec![copy_local(r)], None);
        }
        Shape::ManyCopies => {
            let short = fb.block();
            fb.ret(short, int(102, Ty::U64));
            for _ in 0..70 {
                let (copy, nonempty, next) = (fb.local(Ty::U64), fb.local(Ty::Bool), fb.block());
                fb.assign(after, copy, Rvalue::Use(copy_place(field(xs, 1))));
                fb.assign(
                    after,
                    nonempty,
                    bin(BinOp::Lt, int(0, Ty::U64), copy_local(copy)),
                );
                fb.branch(after, nonempty, next, short);
                after = next;
            }
        }
        _ => {}
    }
    // The later loop: `i < n` (or `i <= n`), then `cast i as u64 < xs.1`; for `Outer`, run
    // twice by a loop around it.
    let (start, ended) = if shape == Shape::Outer {
        let (k, ck, k2) = (fb.local(Ty::I64), fb.local(Ty::Bool), fb.local(Ty::I64));
        let [oh, init, next]: [BlockId; 3] = std::array::from_fn(|_| fb.block());
        fb.assign(after, k, Rvalue::Use(int(0, Ty::I64)));
        fb.goto(after, oh);
        fb.assign(oh, ck, bin(BinOp::Lt, copy_local(k), int(2, Ty::I64)));
        fb.branch(oh, ck, init, done);
        fb.assign(next, k2, bin(BinOp::Add, copy_local(k), int(1, Ty::I64)));
        fb.assign(next, k, Rvalue::Use(copy_local(k2)));
        fb.goto(next, oh);
        (init, next)
    } else {
        (after, done)
    };
    let i = fb.local(Ty::I64);
    fb.assign(start, i, Rvalue::Use(int(0, Ty::I64)));
    fb.goto(start, h2);
    let c2 = fb.local(Ty::Bool);
    let op = if matches!(shape, Shape::UpToN | Shape::ConstUpTo) {
        BinOp::Le
    } else {
        BinOp::Lt
    };
    fb.assign(h2, c2, bin(op, copy_local(i), bound(shape)));
    fb.branch(h2, c2, b2, ended);
    let (u, len, chk) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
    fb.assign(b2, u, Rvalue::Cast(copy_local(i), Ty::U64));
    fb.assign(b2, len, Rvalue::Use(copy_place(field(xs, 1))));
    fb.assign(b2, chk, bin(BinOp::Lt, copy_local(u), copy_local(len)));
    fb.branch(b2, chk, ok, fail);
    let i2 = fb.local(Ty::I64);
    fb.assign(ok, i2, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    fb.assign(ok, i, Rvalue::Use(copy_local(i2)));
    fb.goto(ok, h2);
    fb.ret(done, int(7, Ty::U64));
    fb.ret(fail, int(101, Ty::U64));
    pb.add(fb.finish());
    (pb.finish(), b2)
}

fn run_main(p: &Program, n: i64) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp
        .call_symbol("main", &[n as u64])
        .expect("main returns")
}

/// Runs `shape` before and after the pass for counts around 0; returns what the later loop's
/// check was decided to.
fn decide_and_compare(shape: Shape) -> Option<bool> {
    let (orig, check) = program(shape);
    let mut p = orig.clone();
    let aggs = p.aggs.clone();
    let main = p.funcs.len() - 1;
    run(&aggs, &mut p.funcs[main]);
    assert_valid(&p);
    for n in [-3i64, -1, 0, 1, 2, 5, 9] {
        assert_eq!(run_main(&p, n), run_main(&orig, n), "{shape:?}: n {n}");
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
fn a_later_loop_over_the_count_pushed_needs_no_check() {
    assert_eq!(decide_and_compare(Shape::Plain), Some(true));
}

#[test]
fn a_store_of_the_length_or_a_call_given_the_array_keeps_the_check() {
    for shape in [
        Shape::LengthStored,
        Shape::Escaped,
        Shape::EscapedTwice,
        Shape::GrowStoresLength,
    ] {
        assert_eq!(decide_and_compare(shape), None, "{shape:?}");
    }
}

#[test]
fn a_later_loop_up_to_the_count_keeps_the_check() {
    assert_eq!(decide_and_compare(Shape::UpToN), None);
}

#[test]
fn a_later_loop_inside_another_needs_no_check() {
    assert_eq!(decide_and_compare(Shape::Outer), Some(true));
}

#[test]
fn checks_of_copies_nothing_reads_again_leave_room_for_the_length_s_facts() {
    assert_eq!(decide_and_compare(Shape::ManyCopies), Some(true));
}

#[test]
fn loops_to_a_constant_count_need_no_check_below_it() {
    assert_eq!(decide_and_compare(Shape::ConstN), Some(true));
    assert_eq!(decide_and_compare(Shape::ConstUpTo), None);
}
