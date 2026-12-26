//! Unit tests for merging the ways out with a callee's error.

use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, Const, Linkage};

/// Exported `main(out)`: a call of the throwing `step(&r)` per entry of `tails`, each with a result
/// of its own, whose error notes its place, sets the tag of the result at `out` to that entry and
/// hands the error on. Returns the calls of std's `fillThrownAt` left after the pass and
/// `simplify_cfg`, and whether each error still reaches `out`.
fn fills(tails: &[i128]) -> (usize, usize) {
    let mut pb = ProgramBuilder::new();
    let result = pb.agg("Result<(), Error>", 16, 8, &[(Ty::U8, 0), (Ty::Ptr, 8)]);
    let step = pb.ext("velt_test_step", &[Ty::Ptr], Ty::Unit, false);
    let set = pb.ext("velt_test_set", &[Ty::Ptr], Ty::Unit, false);
    let name = velt_vir::mangle::mangle(velt_common::std_hook!(fill_thrown_at));
    let mut fb = FuncBuilder::new(&name, &[Ty::Ptr], Ty::Unit, Linkage::Internal);
    let b = fb.block();
    let at = fb.param(0);
    let b = fb.call(b, Callee::Extern(set), vec![copy_local(at)], None);
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let fill = pb.add(fb.finish());

    let mut fb = FuncBuilder::export("main", &[Ty::Ptr], Ty::Unit);
    let out = fb.param(0);
    let part = |n: u32| {
        let mut p = deref(out, Ty::Agg(result));
        p.proj.push(Proj::Field(n));
        p
    };
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let mut b = fb.block();
    for (i, tail) in tails.iter().enumerate() {
        let (r, at) = (fb.local(Ty::Agg(result)), fb.local(Ty::Ptr));
        let failed = fb.local(Ty::Bool);
        fb.assign(b, at, Rvalue::AddrOf(Place::local(r)));
        b = fb.call(b, Callee::Extern(step), vec![copy_local(at)], None);
        let tag = copy_place(field(r, 0));
        fb.assign(b, failed, bin(BinOp::Ne, tag, int(0, Ty::U8)));
        let (bad, good) = (fb.block(), fb.block());
        fb.branch(b, failed, bad, good);
        let place = Operand::Const(Const::Static(pb.stat(&[b'a' + i as u8], 1)), Ty::Ptr);
        let bad = fb.call(bad, Callee::Func(fill), vec![place], None);
        fb.push(bad, Stmt::Assign(part(0), Rvalue::Use(int(*tail, Ty::U8))));
        let err = copy_place(field(r, 1));
        fb.push(bad, Stmt::Assign(part(1), Rvalue::Use(err)));
        fb.ret(bad, unit());
        b = good;
    }
    fb.ret(b, unit());
    let main = pb.add(fb.finish()).0 as usize;
    let mut p = pb.finish();
    let hook = hook(&p).expect("the hook");
    assert_eq!(run(&p.aggs, hook, &mut p.funcs[main]), {
        let same = |t: &i128| tails.iter().filter(|u| *u == t).count() > 1;
        tails.iter().any(same)
    });
    crate::simplify_cfg::run(&mut p.funcs[main]);
    assert_valid(&p);
    let f = &p.funcs[main];
    let calls = f.blocks.iter().filter(
        |b| matches!(&b.term, Terminator::Call { callee: Callee::Func(g), .. } if *g == fill),
    );
    // The errors read, by the result they are read from.
    let reads = (f.blocks.iter().flat_map(|b| &b.stmts)).filter(|s| {
        matches!(s, Stmt::Assign(_, Rvalue::Use(Operand::Copy(q)))
            if q.proj == [Proj::Field(1)])
    });
    (calls.count(), reads.count())
}

#[test]
fn ways_out_that_end_the_same_note_their_place_by_one_call() {
    assert_eq!(fills(&[1, 1, 1]), (1, 3));
}

#[test]
fn ways_out_that_go_on_differently_stay_apart() {
    assert_eq!(fills(&[1, 2]), (2, 2));
    assert_eq!(fills(&[1, 2, 1]), (2, 3));
}

/// A callee inlined into `main` writes its error into `inner` through a pointer, and `main`
/// then hands on what is in `inner`, all in one block after the call that notes the place.
#[test]
fn a_read_after_a_write_through_a_pointer_stays_after_it() {
    let mut pb = ProgramBuilder::new();
    let result = pb.agg("Result<(), Error>", 16, 8, &[(Ty::U8, 0), (Ty::Ptr, 8)]);
    let step = pb.ext("velt_test_step", &[Ty::Ptr], Ty::Unit, false);
    let set = pb.ext("velt_test_set", &[Ty::Ptr], Ty::Unit, false);
    let name = velt_vir::mangle::mangle(velt_common::std_hook!(fill_thrown_at));
    let mut fb = FuncBuilder::new(&name, &[Ty::Ptr], Ty::Unit, Linkage::Internal);
    let b = fb.block();
    let at = fb.param(0);
    let b = fb.call(b, Callee::Extern(set), vec![copy_local(at)], None);
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let fill = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[Ty::Ptr], Ty::Unit);
    let out = fb.param(0);
    let through = |p: Local, n: u32| {
        let mut q = deref(p, Ty::Agg(result));
        q.proj.push(Proj::Field(n));
        q
    };
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let (inner, p) = (fb.local(Ty::Agg(result)), fb.local(Ty::Ptr));
    let mut b = fb.block();
    fb.assign(b, p, Rvalue::AddrOf(Place::local(inner)));
    for i in 0..2u8 {
        let (r, at) = (fb.local(Ty::Agg(result)), fb.local(Ty::Ptr));
        let failed = fb.local(Ty::Bool);
        fb.assign(b, at, Rvalue::AddrOf(Place::local(r)));
        b = fb.call(b, Callee::Extern(step), vec![copy_local(at)], None);
        fb.assign(
            b,
            failed,
            bin(BinOp::Ne, copy_place(field(r, 0)), int(0, Ty::U8)),
        );
        let (bad, good) = (fb.block(), fb.block());
        fb.branch(b, failed, bad, good);
        let place = Operand::Const(Const::Static(pb.stat(&[b'a' + i], 1)), Ty::Ptr);
        let bad = fb.call(bad, Callee::Func(fill), vec![place], None);
        fb.push(
            bad,
            Stmt::Assign(through(p, 1), Rvalue::Use(copy_place(field(r, 1)))),
        );
        fb.push(
            bad,
            Stmt::Assign(through(out, 1), Rvalue::Use(copy_place(field(inner, 1)))),
        );
        fb.push(
            bad,
            Stmt::Assign(through(out, 0), Rvalue::Use(int(1, Ty::U8))),
        );
        fb.ret(bad, unit());
        b = good;
    }
    fb.ret(b, unit());
    let main = pb.add(fb.finish()).0 as usize;
    let mut prog = pb.finish();
    let hook = hook(&prog).unwrap();
    run(&prog.aggs, hook, &mut prog.funcs[main]);
    // Where `inner` is read, the write through `p` must come before it: in the same block.
    let writes = |s: &Stmt| matches!(s, Stmt::Assign(q, _) if q.local == p && !q.proj.is_empty());
    let reads =
        |s: &Stmt| matches!(s, Stmt::Assign(_, Rvalue::Use(Operand::Copy(q))) if q.local == inner);
    let live = [&prog.funcs[main]];
    for f in live {
        for (i, b) in f.blocks.iter().enumerate() {
            if let Some(r) = b.stmts.iter().position(reads) {
                let w = b.stmts.iter().position(writes);
                assert!(
                    w.is_some_and(|w| w < r),
                    "bb{i} reads `inner` before it is written:\n{prog}"
                );
            }
        }
    }
}
