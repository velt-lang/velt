//! Unit tests for deciding range checks on hand-built VIR.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, BlockId, Local, LocalDecl, Place, Program};

/// The constant a block's branch was decided to, if it was.
fn decided(f: &Function, b: BlockId) -> Option<bool> {
    match &f.blocks[b.0 as usize].term {
        Terminator::Branch {
            cond: Operand::Const(Const::Bool(v), _),
            ..
        } => Some(*v),
        _ => None,
    }
}

/// `check(len, b)`: returns 1 unless `len >= 128 && b <= len - 128` (a node of 128 words at
/// `b` lies inside an array of `len`), then 2 if `b + off > len - 2` (a vector load at
/// `b + off` would not fit), else 0. With `bump`, `b` is reassigned after its check.
fn check_program(off: i128, bump: bool) -> (Program, BlockId) {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("check", &[Ty::U64, Ty::U64], Ty::U64);
    let (len, b) = (fb.param(0), fb.param(1));
    let (t1, lm, t2, at, lm2, t3) = (
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    let (b0, b1, b2, fail, out, ok) = (
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
    );
    fb.assign(b0, t1, bin(BinOp::Lt, copy_local(len), int(128, Ty::U64)));
    fb.branch(b0, t1, fail, b1);
    fb.assign(b1, lm, bin(BinOp::Sub, copy_local(len), int(128, Ty::U64)));
    fb.assign(b1, t2, bin(BinOp::Gt, copy_local(b), copy_local(lm)));
    fb.branch(b1, t2, fail, b2);
    if bump {
        fb.assign(b2, b, bin(BinOp::Add, copy_local(b), int(1, Ty::U64)));
    }
    fb.assign(b2, at, bin(BinOp::Add, copy_local(b), int(off, Ty::U64)));
    fb.assign(b2, lm2, bin(BinOp::Sub, copy_local(len), int(2, Ty::U64)));
    fb.assign(b2, t3, bin(BinOp::Gt, copy_local(at), copy_local(lm2)));
    fb.branch(b2, t3, out, ok);
    fb.ret(fail, int(1, Ty::U64));
    fb.ret(out, int(2, Ty::U64));
    fb.ret(ok, int(0, Ty::U64));
    pb.add(fb.finish());
    (pb.finish(), b2)
}

fn run_check(p: &Program, len: u64, b: u64) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp.call_symbol("check", &[len, b]).expect("runs")
}

#[test]
fn a_load_inside_a_checked_node_needs_no_check() {
    let (mut p, b2) = check_program(126, false);
    assert!(run(&[], &mut p.funcs[0]));
    assert_valid(&p);
    assert_eq!(decided(&p.funcs[0], b2), Some(false));
    // Behaviour at the edges, including where `b + 126` or `len - 128` would wrap.
    for (len, b) in [
        (128, 0),
        (1000, 872),
        (1000, 873),
        (127, 0),
        (u64::MAX, u64::MAX - 128),
        (u64::MAX, u64::MAX),
    ] {
        let (orig, _) = check_program(126, false);
        assert_eq!(
            run_check(&p, len, b),
            run_check(&orig, len, b),
            "len {len}, b {b}"
        );
    }
}

#[test]
fn a_load_past_the_checked_range_keeps_its_check() {
    let (mut p, b2) = check_program(127, false);
    run(&[], &mut p.funcs[0]);
    assert_eq!(decided(&p.funcs[0], b2), None);
}

#[test]
fn a_reassigned_base_keeps_its_check() {
    let (mut p, b2) = check_program(6, true);
    run(&[], &mut p.funcs[0]);
    assert_eq!(decided(&p.funcs[0], b2), None);
}

/// `sum(len, b)`: after the node check, `for j = 0; j < 6; j += 2` loads at `b + 2 + j`
/// behind `b + 2 + j > len - 2` (the index words of a node), summing `j`. The loop's own test
/// bounds `j`, so the load's check is decided.
#[test]
fn a_loop_counter_bounded_by_its_test_needs_no_check() {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("sum", &[Ty::U64, Ty::U64], Ty::U64);
    let (len, b) = (fb.param(0), fb.param(1));
    let l = |fb: &mut FuncBuilder, t| fb.local(t);
    let (t1, lm, t2, j, s, tj, at0, at, lm2, t3) = (
        l(&mut fb, Ty::Bool),
        l(&mut fb, Ty::U64),
        l(&mut fb, Ty::Bool),
        l(&mut fb, Ty::U64),
        l(&mut fb, Ty::U64),
        l(&mut fb, Ty::Bool),
        l(&mut fb, Ty::U64),
        l(&mut fb, Ty::U64),
        l(&mut fb, Ty::U64),
        l(&mut fb, Ty::Bool),
    );
    let (b0, b1, pre, head, body, load, fail, exit) = (
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
    );
    fb.assign(b0, t1, bin(BinOp::Lt, copy_local(len), int(128, Ty::U64)));
    fb.branch(b0, t1, fail, b1);
    fb.assign(b1, lm, bin(BinOp::Sub, copy_local(len), int(128, Ty::U64)));
    fb.assign(b1, t2, bin(BinOp::Gt, copy_local(b), copy_local(lm)));
    fb.branch(b1, t2, fail, pre);
    fb.assign(pre, j, Rvalue::Use(int(0, Ty::U64)));
    fb.assign(pre, s, Rvalue::Use(int(0, Ty::U64)));
    fb.goto(pre, head);
    fb.assign(head, tj, bin(BinOp::Lt, copy_local(j), int(6, Ty::U64)));
    fb.branch(head, tj, body, exit);
    fb.assign(body, at0, bin(BinOp::Add, copy_local(b), int(2, Ty::U64)));
    fb.assign(body, at, bin(BinOp::Add, copy_local(at0), copy_local(j)));
    fb.assign(body, lm2, bin(BinOp::Sub, copy_local(len), int(2, Ty::U64)));
    fb.assign(body, t3, bin(BinOp::Gt, copy_local(at), copy_local(lm2)));
    fb.branch(body, t3, fail, load);
    fb.assign(load, s, bin(BinOp::Add, copy_local(s), copy_local(j)));
    fb.assign(load, j, bin(BinOp::Add, copy_local(j), int(2, Ty::U64)));
    fb.goto(load, head);
    fb.ret(fail, int(100, Ty::U64));
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let orig = p.clone();
    assert!(run(&[], &mut p.funcs[0]));
    assert_valid(&p);
    assert_eq!(decided(&p.funcs[0], body), Some(false));
    let call = |p: &Program, len: u64, b: u64| {
        Interp::new(p, RecordingHost::default())
            .call_symbol("sum", &[len, b])
            .expect("runs")
    };
    for (len, b) in [(128, 0), (500, 372), (500, 373), (10, 0)] {
        assert_eq!(call(&p, len, b), call(&orig, len, b), "len {len}, b {b}");
    }
}

/// An element check `i < len` after `i <= len - 8` checked for a base `i`, at `i + 7`.
#[test]
fn an_element_check_follows_from_a_range_check() {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("get", &[Ty::U64, Ty::U64], Ty::U64);
    let (len, i) = (fb.param(0), fb.param(1));
    let (t1, lm, t2, at, t3) = (
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    let (b0, b1, b2, fail, ok) = (fb.block(), fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(b0, t1, bin(BinOp::Lt, copy_local(len), int(8, Ty::U64)));
    fb.branch(b0, t1, fail, b1);
    fb.assign(b1, lm, bin(BinOp::Sub, copy_local(len), int(8, Ty::U64)));
    fb.assign(b1, t2, bin(BinOp::Gt, copy_local(i), copy_local(lm)));
    fb.branch(b1, t2, fail, b2);
    fb.assign(b2, at, bin(BinOp::Add, copy_local(i), int(7, Ty::U64)));
    fb.assign(b2, t3, bin(BinOp::Lt, copy_local(at), copy_local(len)));
    fb.branch(b2, t3, ok, fail);
    fb.ret(fail, int(1, Ty::U64));
    fb.ret(ok, int(0, Ty::U64));
    pb.add(fb.finish());
    let mut p = pb.finish();
    assert!(run(&[], &mut p.funcs[0]));
    assert_eq!(decided(&p.funcs[0], b2), Some(true));
    let _ = Local(0);
}

/// `node(p, b)` with `p` a frozen pointer to an array header `{ data, len, cap }`: the range
/// check and the element check each read `(*p).len` themselves, as lowering emits them, and
/// the two reads are one value (`frozen`), so the element check is decided.
#[test]
fn a_frozen_length_read_twice_is_one_value() {
    use velt_vir::vir::{ParamAttrs, Place, Proj};
    let mut pb = ProgramBuilder::new();
    let arr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)],
    );
    let mut fb = FuncBuilder::export("node", &[Ty::Ptr, Ty::U64], Ty::U64);
    let (p, b) = (fb.param(0), fb.param(1));
    let len = || {
        copy_place(Place {
            local: Local(0),
            proj: vec![Proj::Deref(Ty::Agg(arr)), Proj::Field(1)],
        })
    };
    let (l1, t1, lm, t2, l2, at, t3) = (
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    let (b0, b1, b2, fail, ok) = (fb.block(), fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(b0, l1, Rvalue::Use(len()));
    fb.assign(b0, t1, bin(BinOp::Lt, copy_local(l1), int(8, Ty::U64)));
    fb.branch(b0, t1, fail, b1);
    fb.assign(b1, lm, bin(BinOp::Sub, len(), int(8, Ty::U64)));
    fb.assign(b1, t2, bin(BinOp::Gt, copy_local(b), copy_local(lm)));
    fb.branch(b1, t2, fail, b2);
    fb.assign(b2, l2, Rvalue::Use(len()));
    fb.assign(b2, at, bin(BinOp::Add, copy_local(b), int(5, Ty::U64)));
    fb.assign(b2, t3, bin(BinOp::Lt, copy_local(at), copy_local(l2)));
    fb.branch(b2, t3, ok, fail);
    fb.ret(fail, int(1, Ty::U64));
    fb.ret(ok, int(0, Ty::U64));
    let _ = p;
    let mut f = fb.finish();
    let frozen = ParamAttrs {
        frozen: true,
        nonnull: true,
        dereferenceable: 24,
        ..ParamAttrs::default()
    };
    f.param_attrs = vec![frozen, ParamAttrs::default()];
    pb.add(f);
    let mut prog = pb.finish();
    let aggs = prog.aggs.clone();
    assert!(run(&aggs, &mut prog.funcs[0]));
    assert_eq!(decided(&prog.funcs[0], b2), Some(true));
    // Without `frozen` the reads are one value only while nothing writes memory between them:
    // a store into the header's capacity (not an element's store) may be one into its length.
    let mut plain = prog.clone();
    plain.funcs[0].blocks[b2.0 as usize].term = Terminator::Branch {
        cond: copy_local(t3),
        then: ok,
        els: fail,
    };
    plain.funcs[0].param_attrs = vec![];
    let mut unwritten = plain.clone();
    assert!(run(&aggs, &mut unwritten.funcs[0]));
    assert_eq!(decided(&unwritten.funcs[0], b2), Some(true));
    let cap = Place {
        local: Local(0),
        proj: vec![Proj::Deref(Ty::Agg(arr)), Proj::Field(2)],
    };
    plain.funcs[0].blocks[b2.0 as usize]
        .stmts
        .insert(0, Stmt::Assign(cap, Rvalue::Use(int(0, Ty::U64))));
    assert!(!run(&aggs, &mut plain.funcs[0]));
}

/// `len < 8 || b > len - 8` lowered with a join (`x = c1; branch c1 -> B / R; R: x = c2;
/// goto B; B: branch x`): threaded, so each comparison guards its own edge, and the access at
/// `b + 7` after it is decided.
#[test]
fn an_or_lowered_through_a_bool_join_is_threaded() {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("or", &[Ty::U64, Ty::U64], Ty::U64);
    let (len, b) = (fb.param(0), fb.param(1));
    let (c1, x, lm, c2, at, t3) = (
        fb.local(Ty::Bool),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    let (b0, r, join, body, fail, ok) = (
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
    );
    fb.assign(b0, c1, bin(BinOp::Lt, copy_local(len), int(8, Ty::U64)));
    fb.assign(b0, x, Rvalue::Use(copy_local(c1)));
    fb.branch(b0, c1, join, r);
    fb.assign(r, lm, bin(BinOp::Sub, copy_local(len), int(8, Ty::U64)));
    fb.assign(r, c2, bin(BinOp::Gt, copy_local(b), copy_local(lm)));
    fb.assign(r, x, Rvalue::Use(copy_local(c2)));
    fb.goto(r, join);
    fb.branch(join, x, fail, body);
    fb.assign(body, at, bin(BinOp::Add, copy_local(b), int(7, Ty::U64)));
    fb.assign(body, t3, bin(BinOp::Lt, copy_local(at), copy_local(len)));
    fb.branch(body, t3, ok, fail);
    fb.ret(fail, int(1, Ty::U64));
    fb.ret(ok, int(0, Ty::U64));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let orig = p.clone();
    assert!(run(&[], &mut p.funcs[0]));
    assert_valid(&p);
    assert_eq!(decided(&p.funcs[0], body), Some(true));
    let call = |p: &Program, len: u64, b: u64| {
        Interp::new(p, RecordingHost::default())
            .call_symbol("or", &[len, b])
            .expect("runs")
    };
    for (len, b) in [
        (8, 0),
        (8, 1),
        (7, 0),
        (100, 92),
        (100, 93),
        (u64::MAX, u64::MAX),
    ] {
        assert_eq!(call(&p, len, b), call(&orig, len, b), "len {len}, b {b}");
    }
}

/// A product of two values near 2^64 (here constants, whose interval is exact) overflows
/// `i128` in its low bound too: the value is unknown, not a panic or a wrapped interval, and a
/// range check on it stays.
#[test]
fn a_product_past_i128_is_unknown() {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("check", &[Ty::U64, Ty::U64], Ty::U64);
    let (len, _b) = (fb.param(0), fb.param(1));
    let (m, lm, t) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
    let (b0, out, ok) = (fb.block(), fb.block(), fb.block());
    let big = u64::MAX as i128;
    fb.assign(b0, m, bin(BinOp::Mul, int(big, Ty::U64), int(big, Ty::U64)));
    fb.assign(b0, lm, bin(BinOp::Sub, copy_local(len), int(2, Ty::U64)));
    fb.assign(b0, t, bin(BinOp::Gt, copy_local(m), copy_local(lm)));
    fb.branch(b0, t, out, ok);
    fb.ret(out, int(2, Ty::U64));
    fb.ret(ok, int(0, Ty::U64));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let orig = p.clone();
    run(&[], &mut p.funcs[0]);
    assert_valid(&p);
    assert_eq!(decided(&p.funcs[0], BlockId(0)), None);
    for len in [0, 3, u64::MAX] {
        assert_eq!(run_check(&p, len, 0), run_check(&orig, len, 0), "len {len}");
    }
}

/// `check(len)`: 1 unless `len >= 8`; then `y = 0xFFFF_FFFF_u32 >> 33`, which the backends take
/// modulo 32 (a shift by 1, 2^31 - 1), and 2 if `y > len - 8`, else 0. The count is past the
/// width, so `y` is not known to be 0 and the check stays.
#[test]
fn a_u32_shift_by_32_or_more_is_unknown() {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("check", &[Ty::U64, Ty::U64], Ty::U64);
    let len = fb.param(0);
    let (t0, lm, y, yy, t1) = (
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::U32),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    let (b0, b1, fail, out, ok) = (fb.block(), fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(b0, t0, bin(BinOp::Lt, copy_local(len), int(8, Ty::U64)));
    fb.branch(b0, t0, fail, b1);
    fb.assign(b1, lm, bin(BinOp::Sub, copy_local(len), int(8, Ty::U64)));
    fb.assign(
        b1,
        y,
        bin(BinOp::UShr, int(0xFFFF_FFFF, Ty::U32), int(33, Ty::U32)),
    );
    fb.assign(b1, yy, Rvalue::Cast(copy_local(y), Ty::U64));
    fb.assign(b1, t1, bin(BinOp::Gt, copy_local(yy), copy_local(lm)));
    fb.branch(b1, t1, out, ok);
    fb.ret(fail, int(1, Ty::U64));
    fb.ret(out, int(2, Ty::U64));
    fb.ret(ok, int(0, Ty::U64));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let orig = p.clone();
    run(&[], &mut p.funcs[0]);
    assert_valid(&p);
    assert_eq!(decided(&p.funcs[0], BlockId(1)), None);
    for len in [8, 1000] {
        assert_eq!(run_check(&p, len, 0), run_check(&orig, len, 0), "len {len}");
    }
}

/// `check(len, b)`: `i = b` with `&i` taken, then `i < len` and `i = 3_000_000_000`, and 2 if
/// `i > len - 1`. The comparison proves nothing after the reassignment: an address-taken local is
/// never named by a fact, so the check stays.
#[test]
fn an_address_taken_local_proves_nothing() {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("check", &[Ty::U64, Ty::U64], Ty::U64);
    let (len, b) = (fb.param(0), fb.param(1));
    let (pi, i, t0, lm, t1) = (
        fb.local(Ty::Ptr),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    let (b0, b1, out, ok, other) = (fb.block(), fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(b0, i, Rvalue::Use(copy_local(b)));
    fb.assign(b0, pi, Rvalue::AddrOf(Place::local(i)));
    fb.assign(b0, t0, bin(BinOp::Lt, copy_local(i), copy_local(len)));
    fb.branch(b0, t0, b1, other);
    fb.assign(b1, i, Rvalue::Use(int(3_000_000_000, Ty::U64)));
    fb.assign(b1, lm, bin(BinOp::Sub, copy_local(len), int(1, Ty::U64)));
    fb.assign(b1, t1, bin(BinOp::Gt, copy_local(i), copy_local(lm)));
    fb.branch(b1, t1, out, ok);
    fb.ret(out, int(2, Ty::U64));
    fb.ret(ok, int(0, Ty::U64));
    fb.ret(other, int(7, Ty::U64));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let orig = p.clone();
    run(&[], &mut p.funcs[0]);
    assert_valid(&p);
    assert_eq!(decided(&p.funcs[0], BlockId(1)), None);
    assert_eq!(run_check(&p, 8, 0), run_check(&orig, 8, 0));
}

/// What a padded function (`padded`) holds besides its padding: in an unreachable block, a whole
/// double compared with a constant (`whole`), and a call of an append (`append`, function 1 of
/// the program, an append in `APPENDS`).
#[derive(Clone, Copy)]
struct Counts {
    whole: bool,
    append: bool,
}

/// Per function of a padded program: whether it is an append.
const APPENDS: [bool; 2] = [false, true];

/// `check_program`'s check, in a function padded with `pad` unreachable blocks and `pad` fresh
/// locals compared with 7: assigned in the first block and compared in the check's block, so that
/// all are live in the blocks between (`live_across`), or each compared where it is assigned (an
/// index check's temporaries). Returns the padded program, the original and the check's block.
fn padded(pad: usize, live_across: bool, counts: Counts) -> (Program, Program, BlockId) {
    let (mut p, b2) = check_program(126, false);
    let orig = p.clone();
    if counts.append {
        let mut fb = FuncBuilder::internal("append", &[], Ty::Unit);
        let b = fb.block();
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        p.funcs.push(fb.finish());
    }
    let f = &mut p.funcs[0];
    if counts.whole || counts.append {
        let at = f.blocks.len() as u32;
        let mut stmts = vec![];
        if counts.whole {
            let (w, c) = (
                Local(f.locals.len() as u32),
                Local(f.locals.len() as u32 + 1),
            );
            for ty in [Ty::F64, Ty::Bool] {
                f.locals.push(LocalDecl {
                    ty,
                    name: None,
                    debug: None,
                    lent: false,
                    counts_live: false,
                    rare: false,
                });
            }
            stmts.push(Stmt::Assign(
                Place::local(w),
                Rvalue::Use(float(0.0, Ty::F64)),
            ));
            stmts.push(Stmt::Assign(
                Place::local(c),
                bin(BinOp::Lt, copy_local(w), float(9.0, Ty::F64)),
            ));
        }
        let term = if counts.append {
            Terminator::Call {
                callee: velt_vir::vir::Callee::Func(velt_vir::vir::FuncId(1)),
                args: vec![],
                dest: None,
                next: BlockId(at + 1),
                unwind: None,
            }
        } else {
            Terminator::Goto(BlockId(at + 1))
        };
        f.blocks.push(velt_vir::vir::BasicBlock { stmts, term });
        f.blocks.push(velt_vir::vir::BasicBlock {
            stmts: vec![],
            term: Terminator::Return(int(0, Ty::U64)),
        });
    }
    let first = f.locals.len() as u32;
    for _ in 0..pad {
        f.locals.push(LocalDecl {
            ty: Ty::U64,
            name: None,
            debug: None,
            lent: false,
            counts_live: false,
            rare: false,
        });
        f.locals.push(LocalDecl {
            ty: Ty::Bool,
            name: None,
            debug: None,
            lent: false,
            counts_live: false,
            rare: false,
        });
    }
    for i in 0..pad as u32 {
        let (x, t) = (Local(first + 2 * i), Local(first + 2 * i + 1));
        let compare = Stmt::Assign(
            Place::local(t),
            bin(BinOp::Lt, copy_local(x), int(7, Ty::U64)),
        );
        let at = if live_across { b2.0 as usize } else { 0 };
        f.blocks[at].stmts.insert(0, compare);
        f.blocks[0].stmts.insert(
            0,
            Stmt::Assign(Place::local(x), Rvalue::Use(int(1, Ty::U64))),
        );
        f.blocks.push(velt_vir::vir::BasicBlock {
            stmts: vec![],
            term: Terminator::Return(int(0, Ty::U64)),
        });
    }
    f.locs.clear();
    (p, orig, b2)
}

const COUNTS: Counts = Counts {
    whole: true,
    append: true,
};

#[test]
fn a_function_past_the_work_limit_is_not_analysed() {
    // Blocks times tracked locals live at once past `MAX_WORK`: the check stays, also in a
    // function that counts in whole doubles and appends.
    let pad = MAX_WORK.isqrt() + 10;
    let (mut p, _, b2) = padded(pad, true, COUNTS);
    assert!(p.funcs[0].blocks.len() * pad > MAX_WORK, "past the limit");
    run_with(&[], &APPENDS, &mut p.funcs[0]);
    assert_eq!(decided(&p.funcs[0], b2), None);
}

#[test]
fn a_function_past_the_tracked_limit_is_not_analysed() {
    // Few live at once, but blocks times tracked locals past `MAX_TRACKED_WORK`: the check stays.
    let pad = MAX_TRACKED_WORK.isqrt() + 10;
    let (mut p, _, b2) = padded(pad, false, COUNTS);
    assert!(p.funcs[0].blocks.len() * pad > MAX_TRACKED_WORK);
    run_with(&[], &APPENDS, &mut p.funcs[0]);
    assert_eq!(decided(&p.funcs[0], b2), None);
}

#[test]
fn locals_live_for_a_block_or_two_leave_a_large_function_analysed() {
    // As many tracked locals as past `MAX_WORK` live at once, each live only where it is
    // assigned (an index check's temporaries), in a function that counts in whole doubles and
    // appends: the check is decided.
    let pad = MAX_WORK.isqrt() + 10;
    let (mut p, orig, b2) = padded(pad, false, COUNTS);
    assert!(p.funcs[0].blocks.len() * pad > MAX_WORK);
    run_with(&[], &APPENDS, &mut p.funcs[0]);
    assert_valid(&p);
    assert!(decided(&p.funcs[0], b2).is_some());
    for (len, b) in [(200, 60), (200, 73), (300, 172), (128, 0)] {
        assert_eq!(run_check(&p, len, b), run_check(&orig, len, b));
    }
}

#[test]
fn a_large_function_without_whole_counters_and_appends_is_not_analysed() {
    // Past `MAX_WORK` blocks times tracked locals, with few live at once: only a function with a
    // whole double counter and an append's call is analysed (`worth_a_large_walk`).
    let pad = MAX_WORK.isqrt() + 10;
    for (whole, append, appends) in [
        (false, false, &APPENDS[..]),
        (true, false, &APPENDS[..]),
        (false, true, &APPENDS[..]),
        // The call's callee not an append.
        (true, true, &[false, false][..]),
        // Appends not known (`run`, before inlining).
        (true, true, &[][..]),
    ] {
        let (mut p, _, b2) = padded(pad, false, Counts { whole, append });
        assert!(p.funcs[0].blocks.len() * pad > MAX_WORK);
        run_with(&[], appends, &mut p.funcs[0]);
        assert_eq!(
            decided(&p.funcs[0], b2),
            None,
            "whole {whole}, append {append}"
        );
    }
}

/// `both(p)`: for `n = p & 255` (a value known in `[0, 255]`, a string's length out of its
/// header), a branch on `3 < n` whose two edges go to one block, then `3 < n` again there: 1 for
/// `3 < n <= 100`, 2 for `n > 100`, else 0. The block is reached once with each truth of the
/// first test, so the second is not decided: the length a `slice(3)` clamps, after a `||` its
/// lowering joined into one target, was taken to be at most 3.
fn both_edges_program() -> (Program, BlockId) {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("both", &[Ty::U64], Ty::U64);
    let p = fb.param(0);
    let (n, s, c, d, e) = (
        fb.local(Ty::U64),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::Bool),
        fb.local(Ty::Bool),
    );
    let (b0, b1, b2, small, r1, r2) = (
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
    );
    fb.assign(b0, n, bin(BinOp::BitAnd, copy_local(p), int(255, Ty::U64)));
    fb.assign(b0, s, bin(BinOp::Sub, copy_local(n), int(1, Ty::U64)));
    fb.assign(b0, c, bin(BinOp::Lt, int(3, Ty::U64), copy_local(n)));
    fb.branch(b0, c, b1, b1);
    fb.assign(b1, d, bin(BinOp::Lt, int(3, Ty::U64), copy_local(n)));
    fb.branch(b1, d, b2, small);
    fb.assign(b2, e, bin(BinOp::Lt, copy_local(s), int(100, Ty::U64)));
    fb.branch(b2, e, r1, r2);
    fb.ret(small, int(0, Ty::U64));
    fb.ret(r1, int(1, Ty::U64));
    fb.ret(r2, int(2, Ty::U64));
    pb.add(fb.finish());
    (pb.finish(), b1)
}

#[test]
fn a_branch_with_both_edges_into_one_block_joins_them() {
    let (mut p, b1) = both_edges_program();
    let orig = p.clone();
    run(&[], &mut p.funcs[0]);
    assert_valid(&p);
    assert_eq!(decided(&p.funcs[0], b1), None);
    for n in [0, 3, 4, 10, 101, 255, 256 + 7, u64::MAX] {
        let got = Interp::new(&p, RecordingHost::default()).call_symbol("both", &[n]);
        let want = Interp::new(&orig, RecordingHost::default()).call_symbol("both", &[n]);
        assert_eq!(got.expect("runs"), want.expect("runs"), "p {n}");
    }
}
