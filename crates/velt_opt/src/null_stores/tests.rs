//! Unit tests of the removal of null stores no read sees.

use super::*;
use crate::testkit::builder::*;
use velt_vir::vir::{BinOp, BlockId, Callee, ExternId, Terminator};

fn null() -> Rvalue {
    Rvalue::Use(int(0, Ty::Ptr))
}

/// `p = null; loop: p = &x; c = p != null; loop or return`, and what the test adds.
struct Loop {
    fb: FuncBuilder,
    p: Local,
    c: Local,
    entry: BlockId,
    body: BlockId,
    exit: BlockId,
}

fn start() -> Loop {
    let mut fb = FuncBuilder::internal("f", &[Ty::Bool], Ty::Unit);
    let (x, p, c) = (fb.local(Ty::I64), fb.local(Ty::Ptr), fb.local(Ty::Bool));
    let (entry, body, exit) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, p, null());
    fb.goto(entry, body);
    fb.assign(body, p, Rvalue::AddrOf(Place::local(x)));
    fb.term(
        exit,
        Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
    );
    Loop {
        fb,
        p,
        c,
        entry,
        body,
        exit,
    }
}

/// `c = p != null` in `b`.
fn read(l: &mut Loop, b: BlockId) {
    let rv = bin(BinOp::Ne, copy_local(l.p), int(0, Ty::Ptr));
    l.fb.assign(b, l.c, rv);
}

fn nulls(f: &Function) -> usize {
    let stmts = f.blocks.iter().flat_map(|b| &b.stmts);
    stmts.filter(|s| null_store(s).is_some()).count()
}

#[test]
fn a_null_every_read_comes_after_the_other_assignment_of_goes() {
    let mut l = start();
    let at = l.body;
    read(&mut l, at);
    l.fb.branch(l.body, Local(0), l.body, l.exit);
    let mut f = l.fb.finish();
    assert!(run(&mut f));
    assert_eq!(nulls(&f), 0);
    assert_eq!(f.blocks[1].stmts.len(), 2);
}

#[test]
fn a_null_read_on_some_path_stays() {
    // The exit reads `p`, and can be reached without the loop.
    let mut l = start();
    l.fb.branch(l.entry, Local(0), l.body, l.exit);
    l.fb.goto(l.body, l.exit);
    let at = l.exit;
    read(&mut l, at);
    let mut f = l.fb.finish();
    assert!(!run(&mut f));
    assert_eq!(nulls(&f), 1);
}

#[test]
fn a_null_read_in_the_next_iteration_stays() {
    // The loop reads `p` before it assigns it again, and nulls it at its end: both nulls stay.
    let mut l = start();
    let rv = bin(BinOp::Ne, copy_local(l.p), int(0, Ty::Ptr));
    l.fb.assign(l.body, l.p, null());
    l.fb.branch(l.body, Local(0), l.body, l.exit);
    let mut f = l.fb.finish();
    let body = &mut f.blocks[l.body.0 as usize].stmts;
    body.insert(0, Stmt::Assign(Place::local(l.c), rv));
    assert!(!run(&mut f));
    assert_eq!(nulls(&f), 2);
}

#[test]
fn a_null_read_through_the_pointer_or_by_a_call_stays() {
    for deref_read in [true, false] {
        let mut l = start();
        l.fb.branch(l.entry, Local(0), l.body, l.exit);
        l.fb.goto(l.body, l.exit);
        if deref_read {
            let at = deref(l.p, Ty::I64);
            l.fb.push(l.exit, Stmt::Assign(at, Rvalue::Use(int(1, Ty::I64))));
        } else {
            let next = l.fb.call(
                l.exit,
                Callee::Extern(ExternId(0)),
                vec![copy_local(l.p)],
                None,
            );
            l.fb.ret(next, Operand::Const(Const::Unit, Ty::Unit));
        }
        let mut f = l.fb.finish();
        assert!(!run(&mut f), "deref_read {deref_read}");
        assert_eq!(nulls(&f), 1);
    }
}

#[test]
fn more_candidates_than_one_batch_and_one_null_seen_among_them() {
    let n = BATCH + 5;
    let mut fb = FuncBuilder::internal("f", &[], Ty::Unit);
    let (x, c) = (fb.local(Ty::I64), fb.local(Ty::Bool));
    let b = fb.block();
    let ps: Vec<Local> = (0..n).map(|_| fb.local(Ty::Ptr)).collect();
    ps.iter().for_each(|&p| fb.assign(b, p, null()));
    let seen = ps[n - 2];
    fb.assign(b, c, bin(BinOp::Ne, copy_local(seen), int(0, Ty::Ptr)));
    for &p in &ps {
        fb.assign(b, p, Rvalue::AddrOf(Place::local(x)));
        fb.assign(b, c, bin(BinOp::Ne, copy_local(p), int(0, Ty::Ptr)));
    }
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let mut f = fb.finish();
    assert!(run(&mut f));
    assert_eq!(nulls(&f), 1);
    assert_eq!(null_store(&f.blocks[0].stmts[0]), Some(seen));
}

#[test]
fn two_other_assignments_or_an_unknown_one_are_left() {
    // `p` is assigned an address twice; `q` the result of a computation.
    let mut fb = FuncBuilder::internal("f", &[Ty::Ptr], Ty::Unit);
    let (x, p, q, c) = (
        fb.local(Ty::I64),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::Bool),
    );
    let b = fb.block();
    fb.assign(b, p, null());
    fb.assign(b, q, null());
    fb.assign(b, p, Rvalue::AddrOf(Place::local(x)));
    fb.assign(b, p, Rvalue::AddrOf(Place::local(x)));
    let offset = bin(BinOp::PtrAdd, copy_local(Local(0)), int(8, Ty::U64));
    fb.assign(b, q, offset);
    fb.assign(b, c, bin(BinOp::Eq, copy_local(p), copy_local(q)));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let mut f = fb.finish();
    assert!(!run(&mut f));
    assert_eq!(nulls(&f), 2);
}

/// Values not of the lowering's shape: `p` the address of a field behind a pointer, `q` a copy
/// of a register assigned twice. Each null is read by nothing, but stays.
#[test]
fn other_values_than_the_lowerings_are_left() {
    let mut fb = FuncBuilder::internal("f", &[Ty::Ptr], Ty::Unit);
    let (x, p, q, r, c) = (
        fb.local(Ty::I64),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::Bool),
    );
    let b = fb.block();
    fb.assign(b, p, null());
    fb.assign(b, q, null());
    fb.assign(b, p, Rvalue::AddrOf(deref(Local(0), Ty::I64)));
    fb.assign(b, r, Rvalue::AddrOf(Place::local(x)));
    fb.assign(b, r, Rvalue::AddrOf(Place::local(x)));
    fb.assign(b, q, Rvalue::Use(copy_local(r)));
    fb.assign(b, c, bin(BinOp::Eq, copy_local(p), copy_local(q)));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let mut f = fb.finish();
    assert!(!run(&mut f));
    assert_eq!(nulls(&f), 2);
}
