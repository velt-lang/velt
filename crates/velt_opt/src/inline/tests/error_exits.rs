//! What a callee does after an error doesn't count in its size (`error_exits`, #7066).

use super::*;
use velt_vir::vir::{AggId, ExternId, Place, Proj, Stmt};

/// Internal `name(x, out)`: `work` additions, a call of the throwing `inner(&r)`, and its error or
/// the value put into the result at `out`, of the aggregate `result`; `drops` calls of `drop` on
/// the error's way.
fn throwing(
    name: &str,
    (work, drops): (usize, usize),
    result: AggId,
    (inner, drop): (ExternId, ExternId),
) -> Function {
    let mut fb = FuncBuilder::new(name, &[Ty::I64, Ty::Ptr], Ty::Unit, Linkage::Internal);
    let (x, out) = (fb.param(0), fb.param(1));
    let r = fb.local(Ty::Agg(result));
    let (at, tag, failed) = (fb.local(Ty::Ptr), fb.local(Ty::U8), fb.local(Ty::Bool));
    let mut b = fb.block();
    for _ in 0..work {
        fb.assign(b, x, bin(BinOp::Add, copy_local(x), int(1, Ty::I64)));
    }
    fb.assign(b, at, Rvalue::AddrOf(Place::local(r)));
    b = fb.call(b, Callee::Extern(inner), vec![copy_local(at)], None);
    fb.assign(b, tag, Rvalue::Use(copy_place(field(r, 0))));
    fb.assign(b, failed, bin(BinOp::Ne, copy_local(tag), int(0, Ty::U8)));
    let (mut bad, good) = (fb.block(), fb.block());
    fb.branch(b, failed, bad, good);
    let part = |n: u32| {
        let mut p = deref(out, Ty::Agg(result));
        p.proj.push(Proj::Field(n));
        p
    };
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    for _ in 0..drops {
        bad = fb.call(bad, Callee::Extern(drop), vec![copy_local(x)], None);
    }
    for (b, tag, value) in [(bad, 1, copy_place(field(r, 1))), (good, 0, copy_local(x))] {
        fb.push(b, Stmt::Assign(part(0), Rvalue::Use(int(tag, Ty::U8))));
        fb.push(b, Stmt::Assign(part(1), Rvalue::Use(value)));
        fb.ret(b, unit());
    }
    fb.finish()
}

/// Whether `main`'s three calls of a function with `work` and `drops` ([`throwing`]) are inlined,
/// with its result an aggregate named `result`.
fn inlined(result: &str, work: usize, drops: usize) -> bool {
    let mut pb = ProgramBuilder::new();
    let agg = pb.agg(result, 16, 8, &[(Ty::U8, 0), (Ty::I64, 8)]);
    let inner = pb.ext("velt_test_inner", &[Ty::Ptr], Ty::Unit, false);
    let drop = pb.ext("velt_test_drop", &[Ty::I64], Ty::Unit, false);
    let callee = pb.add(throwing("callee", (work, drops), agg, (inner, drop)));
    let mut fb = FuncBuilder::export("main", &[], Ty::I64);
    let (r, at) = (fb.local(Ty::Agg(agg)), fb.local(Ty::Ptr));
    let mut b = fb.block();
    fb.assign(b, at, Rvalue::AddrOf(Place::local(r)));
    for _ in 0..3 {
        let args = vec![int(1, Ty::I64), copy_local(at)];
        b = fb.call(b, Callee::Func(callee), args, None);
    }
    fb.ret(b, copy_place(field(r, 1)));
    let main = pb.add(fb.finish());
    let mut p = pb.finish();
    inline(&mut p);
    calls_to(&p.funcs[main.0 as usize], callee) == 0
}

/// `f32x4.fits`, where the array may be a view whose elements a trap reads: 47 with what follows
/// an error, 36 without. In a program that computes with it, it stayed a call.
#[test]
fn what_follows_an_error_keeps_no_callee_from_being_inlined() {
    assert!(inlined("Result<i64, Error>", 32, 0));
    assert!(inlined("Result<i64, Error>", 32, 20), "drops on its way");
    // A program's own type of that name says nothing about errors.
    assert!(!inlined("main::Result<i64, Error>", 32, 20));
}

/// What it does without an error counts as before.
#[test]
fn a_callee_too_big_without_its_errors_stays_a_call() {
    assert!(!inlined("Result<i64, Error>", 45, 0));
}

/// A callee whose every way ends in an error (`anyTagUnsupported`) is as cold as one that never
/// returns: without its error's way it has no size at all, and it was copied to 387 calls.
#[test]
fn a_callee_that_only_throws_stays_a_call() {
    let mut pb = ProgramBuilder::new();
    let agg = pb.agg("Result<i64, Error>", 16, 8, &[(Ty::U8, 0), (Ty::I64, 8)]);
    let mut fb = FuncBuilder::new("refuse", &[Ty::Ptr], Ty::Unit, Linkage::Internal);
    let b = fb.block();
    let mut tag = deref(fb.param(0), Ty::Agg(agg));
    tag.proj.push(Proj::Field(0));
    fb.push(b, Stmt::Assign(tag, Rvalue::Use(int(1, Ty::U8))));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let refuse = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[Ty::Ptr], Ty::Unit);
    let at = fb.param(0);
    let b = fb.block();
    let b = fb.call(b, Callee::Func(refuse), vec![copy_local(at)], None);
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let main = pb.add(fb.finish());
    let mut p = pb.finish();
    inline(&mut p);
    assert_eq!(calls_to(&p.funcs[main.0 as usize], refuse), 1);
}

/// A function that makes errors of its own counts whole: thirty checks that throw a text each are
/// no small function, and copied to 200 calls they tripled the program's text.
#[test]
fn the_errors_a_callee_makes_itself_count_in_its_size() {
    let mut pb = ProgramBuilder::new();
    let agg = pb.agg("Result<i64, Error>", 16, 8, &[(Ty::U8, 0), (Ty::I64, 8)]);
    let params = [Ty::I64, Ty::Ptr];
    let mut fb = FuncBuilder::new("check", &params, Ty::Unit, Linkage::Internal);
    let (x, out) = (fb.param(0), fb.param(1));
    let part = |n: u32| {
        let mut p = deref(out, Ty::Agg(agg));
        p.proj.push(Proj::Field(n));
        p
    };
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let mut b = fb.block();
    for i in 0..30 {
        let refused = fb.local(Ty::Bool);
        let wrong = bin(BinOp::Eq, copy_local(x), int(1000 + i, Ty::I64));
        fb.assign(b, refused, wrong);
        let (bad, good) = (fb.block(), fb.block());
        fb.branch(b, refused, bad, good);
        fb.push(bad, Stmt::Assign(part(1), Rvalue::Use(int(i, Ty::I64))));
        fb.push(bad, Stmt::Assign(part(0), Rvalue::Use(int(1, Ty::U8))));
        fb.ret(bad, unit());
        b = good;
    }
    fb.push(b, Stmt::Assign(part(0), Rvalue::Use(int(0, Ty::U8))));
    fb.push(b, Stmt::Assign(part(1), Rvalue::Use(copy_local(x))));
    fb.ret(b, unit());
    let check = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[Ty::I64, Ty::Ptr], Ty::Unit);
    let (x, at) = (fb.param(0), fb.param(1));
    let mut b = fb.block();
    for _ in 0..2 {
        b = fb.call(
            b,
            Callee::Func(check),
            vec![copy_local(x), copy_local(at)],
            None,
        );
    }
    fb.ret(b, unit());
    let main = pb.add(fb.finish());
    let mut p = pb.finish();
    inline(&mut p);
    assert_eq!(calls_to(&p.funcs[main.0 as usize], check), 2);
}
