//! A type's tables across `DevSession::reload` (#5220): code tells what an `any` holds by the
//! address of its type's table, so every version uses one copy of a table that is the same, and a
//! version where a type's table is another one restarts.

use velt_vir::vir::Ty::*;

use super::jit::stub_symbols;
use super::*;
use crate::{DevSession, Reload};

/// `made`, which gives the address of the table of `Pair` as code that makes an `any` stores it,
/// and `told`, which gives it as code that converts one compares with (one of them edited at a
/// time), and `run`, called by `velt_main`, which returns whether they are the same. `entries`: how many functions
/// the table points at.
fn program(made: i64, told: i64, entries: usize) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let glue = |name: &str| {
        let mut fb = FuncBuilder::internal(name, &[], Unit);
        let b = fb.block();
        fb.term(b, Terminator::Return(Operand::Const(Const::Unit, Unit)));
        fb.finish()
    };
    let relocs = (["_Gdyndrop_4Pair", "_Gdynformat_4Pair"].iter())
        .take(entries)
        .enumerate()
        .map(|(i, name)| (8 * i as u32, Const::Func(pb.add(glue(name)))))
        .collect();
    let table = pb.stat_with(&[0u8; 16], 8, relocs);
    let mut address = |name: &str, edit: i64| {
        let mut fb = FuncBuilder::internal(name, &[], U64);
        let (a, edited) = (fb.local(U64), fb.local(I64));
        let b = fb.block();
        fb.assign(b, edited, Rvalue::Use(int(edit.into(), I64)));
        let at = Operand::Const(Const::Static(table), Ptr);
        fb.assign(b, a, Rvalue::Cast(at, U64));
        fb.term(b, Terminator::Return(copy_local(a)));
        pb.add(fb.finish())
    };
    let (made, told) = (address("made", made), address("told", told));
    let mut fb = FuncBuilder::internal("run", &[], I32);
    let (x, y) = (fb.local(U64), fb.local(U64));
    let (same, ret) = (fb.local(Bool), fb.local(I32));
    let b = fb.block();
    let next = fb.call(b, Callee::Func(made), vec![], Some(Place::local(x)));
    let next = fb.call(next, Callee::Func(told), vec![], Some(Place::local(y)));
    let eq = Rvalue::Binary(BinOp::Eq, copy_local(x), copy_local(y));
    fb.assign(next, same, eq);
    fb.assign(next, ret, Rvalue::Cast(copy_local(same), I32));
    fb.term(next, Terminator::Return(copy_local(ret)));
    let run = pb.add(fb.finish());
    let (mut fb, b) = main_fb();
    let ret = fb.local(I32);
    let next = fb.call(b, Callee::Func(run), vec![], Some(Place::local(ret)));
    fb.term(next, Terminator::Return(copy_local(ret)));
    pb.add(fb.finish());
    pb.p
}

#[test]
fn versions_share_a_table_that_is_the_same() {
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&program(1, 1, 2)).expect("load").main();
    assert_eq!(main(), 1);
    // Each swap compiles one of the two: the other keeps the first version's address, or the
    // one of the swap before.
    for (made, told) in [(1, 2), (2, 2), (3, 2), (3, 3)] {
        let outcome = session.reload(&program(made, told, 2));
        assert_eq!(outcome, Ok(Reload::Swapped { functions: 1 }));
        assert_eq!(main(), 1, "made {made}, told {told}");
    }
}

#[test]
fn a_changed_table_restarts() {
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&program(1, 1, 1)).expect("load").main();
    let outcome = session.reload(&program(1, 1, 2));
    let reason = "the table of Pair changed".to_string();
    assert_eq!(outcome, Ok(Reload::Restart(reason)));
    assert_eq!(main(), 1);
}
