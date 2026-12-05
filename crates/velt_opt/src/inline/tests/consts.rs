//! Which locals hold a constant, for a brought call's limit in later rounds (`Consts`, #4336).

use super::super::consts::Consts;
use super::*;
use velt_vir::vir::{BlockId, Local, Place};

/// A function whose locals `make` assigns, from its param, starting in its first block and
/// returning the block to return from; `Consts` of it.
fn consts_of(make: impl FnOnce(&mut FuncBuilder, BlockId, Local) -> BlockId) -> Consts {
    let mut fb = FuncBuilder::new("f", &[Ty::I64], Ty::I64, Linkage::Internal);
    let x = fb.param(0);
    let b = fb.block();
    let last = make(&mut fb, b, x);
    fb.ret(last, copy_local(x));
    Consts::of(&fb.finish())
}

#[test]
fn a_constant_operand_is_passed() {
    let c = consts_of(|_, b, _| b);
    assert!(c.passed(&[copy_local(Local(0)), boolean(true)]));
    assert!(!c.passed(&[copy_local(Local(0))]), "a param");
}

#[test]
fn a_local_is_a_constant_when_every_assignment_is_one() {
    let (mut k, mut copy, mut counter, mut result) = (Local(0), Local(0), Local(0), Local(0));
    let c = consts_of(|fb, b, x| {
        k = fb.local(Ty::I64);
        fb.assign(b, k, Rvalue::Use(int(97, Ty::I64)));
        copy = fb.local(Ty::I64);
        fb.assign(b, copy, Rvalue::Cast(copy_local(k), Ty::I64));
        counter = fb.local(Ty::I64);
        fb.assign(b, counter, Rvalue::Use(int(0, Ty::I64)));
        fb.assign(
            b,
            counter,
            bin(BinOp::Add, copy_local(counter), copy_local(x)),
        );
        result = fb.local(Ty::I64);
        fb.assign(b, result, Rvalue::Use(int(1, Ty::I64)));
        let next = fb.block();
        fb.term(
            b,
            Terminator::Call {
                callee: Callee::Func(FuncId(0)),
                args: vec![],
                dest: Some(Place::local(result)),
                next,
                unwind: None,
            },
        );
        next
    });
    assert!(c.passed(&[copy_local(k)]));
    assert!(c.passed(&[copy_local(copy)]), "a cast of a constant local");
    assert!(!c.passed(&[copy_local(counter)]), "a counter from 0");
    assert!(!c.passed(&[copy_local(result)]), "a call's result");
}

#[test]
fn a_closure_and_its_address_are_constants() {
    // A closure is its function and its environment: inlined, the callee calls the function.
    let mut pb = ProgramBuilder::new();
    let clo = pb.agg("closure", 16, 8, &[(Ty::Ptr, 0), (Ty::Ptr, 8)]);
    let pair = pb.agg("pair", 16, 8, &[(Ty::I64, 0), (Ty::I64, 8)]);
    let (mut c, mut at, mut mixed, mut stored) = (Local(0), Local(0), Local(0), Local(0));
    let consts = consts_of(|fb, b, x| {
        c = fb.local(Ty::Agg(clo));
        // An environment the function computes: the closure is known by its function alone.
        let env = fb.local(Ty::Ptr);
        fb.assign(b, env, Rvalue::Cast(copy_local(x), Ty::Ptr));
        let env = copy_local(env);
        let f = Operand::Const(Const::Func(FuncId(0)), Ty::Ptr);
        fb.assign(b, c, Rvalue::Aggregate(clo, vec![f, env]));
        at = fb.local(Ty::Ptr);
        fb.assign(b, at, Rvalue::AddrOf(Place::local(c)));
        mixed = fb.local(Ty::Agg(pair));
        fb.assign(
            b,
            mixed,
            Rvalue::Aggregate(pair, vec![int(1, Ty::I64), copy_local(x)]),
        );
        stored = fb.local(Ty::Agg(pair));
        fb.assign(
            b,
            stored,
            Rvalue::Aggregate(pair, vec![int(1, Ty::I64), int(2, Ty::I64)]),
        );
        fb.push(
            b,
            Stmt::Assign(field(stored, 1), Rvalue::Use(copy_local(x))),
        );
        b
    });
    assert!(consts.passed(&[copy_local(c)]));
    assert!(consts.passed(&[copy_local(at)]), "its address");
    assert!(
        !consts.passed(&[copy_local(mixed)]),
        "a value with a field of the param"
    );
    assert!(!consts.passed(&[copy_local(stored)]), "a field stored into");
}
