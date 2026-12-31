//! A type's tables across `DevSession::reload` (#5220): code tells what an `any` holds by the
//! address of its type's table, so every version uses one copy of a table that is the same, and a
//! version where a type's table is another one restarts. But for what it has as the program asks for it
//! (`velt_vir::asked_slots`), which is written into that copy.

use velt_vir::vir::Ty::*;

use super::jit::stub_symbols;
use super::*;
use crate::{DevSession, Reload};
use velt_vir::asked_slots::CYCLES;

/// `made`, which gives the address of the table of `Pair` as code that makes an `any` stores it,
/// and `told`, which gives it as code that converts one compares with (one of them edited at a
/// time), and `run`, called by `velt_main`, which returns whether they are the same. `entries`: how many functions
/// the table points at.
pub(super) fn program(made: i64, told: i64, entries: usize) -> Program {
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

/// The slot of the table of `Pair` that is filled as the program asks for it, past the end of the table
/// without.
const ASKED: u32 = 24;

/// `made` gives the address of the table of `Pair`; `asks`, called for `velt_main`, calls what the slot
/// [`ASKED`] of it holds, which returns `asks`, or without returns -1. With `twice` the program has the table
/// two times. `cycles`: the number in the slot for the collection of cycles.
fn asking(asks: Option<i64>, twice: bool, cycles: u8) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let mut fb = FuncBuilder::internal("_Ganytruthy_4Pair", &[], Unit);
    let b = fb.block();
    fb.term(b, Terminator::Return(Operand::Const(Const::Unit, Unit)));
    let mut relocs = vec![(0, Const::Func(pb.add(fb.finish())))];
    if let Some(n) = asks {
        let mut fb = FuncBuilder::internal("_Ganynumber_4Pair", &[], I32);
        let b = fb.block();
        fb.term(b, Terminator::Return(int(n.into(), I32)));
        relocs.push((ASKED, Const::Func(pb.add(fb.finish()))));
    }
    let mut bytes = vec![0u8; if asks.is_some() { 32 } else { 16 }];
    if cycles != 0 {
        bytes.resize(CYCLES as usize + 8, 0);
        bytes[CYCLES as usize] = cycles;
    }
    let table = pb.stat_with(&bytes, 8, relocs.clone());
    let mut address = |name: &str, table| {
        let mut fb = FuncBuilder::internal(name, &[], U64);
        let a = fb.local(U64);
        let b = fb.block();
        let at = Operand::Const(Const::Static(table), Ptr);
        fb.assign(b, a, Rvalue::Cast(at, U64));
        fb.term(b, Terminator::Return(copy_local(a)));
        pb.add(fb.finish())
    };
    let made = address("made", table);
    if twice {
        let other = pb.stat_with(&bytes, 8, relocs);
        let mut fb = FuncBuilder::internal("other", &[], U64);
        let a = fb.local(U64);
        let b = fb.block();
        let at = Operand::Const(Const::Static(other), Ptr);
        fb.assign(b, a, Rvalue::Cast(at, U64));
        fb.term(b, Terminator::Return(copy_local(a)));
        pb.add(fb.finish());
    }
    let mut fb = FuncBuilder::internal("asks", &[], I32);
    let ret = fb.local(I32);
    let b = fb.block();
    match asks {
        None => fb.term(b, Terminator::Return(int(-1, I32))),
        Some(_) => {
            let (at, slot, code) = (fb.local(U64), fb.local(Ptr), fb.local(Ptr));
            let next = fb.call(b, Callee::Func(made), vec![], Some(Place::local(at)));
            let there = Rvalue::Binary(BinOp::Add, copy_local(at), int(ASKED.into(), U64));
            fb.assign(next, at, there);
            fb.assign(next, slot, Rvalue::Cast(copy_local(at), Ptr));
            let word = Place {
                local: slot,
                proj: [Proj::Deref(Ptr)].into(),
            };
            fb.assign(next, code, Rvalue::Use(Operand::Copy(word)));
            let callee = Callee::ptr(copy_local(code), vec![], I32);
            let next = fb.call(next, callee, vec![], Some(Place::local(ret)));
            fb.term(next, Terminator::Return(copy_local(ret)));
        }
    }
    let asks = pb.add(fb.finish());
    // (Not by `main` itself, whose code has run.)
    let mut fb = FuncBuilder::internal("run", &[], I32);
    let ret = fb.local(I32);
    let b = fb.block();
    let next = fb.call(b, Callee::Func(asks), vec![], Some(Place::local(ret)));
    fb.term(next, Terminator::Return(copy_local(ret)));
    let run = pb.add(fb.finish());
    let (mut fb, b) = main_fb();
    let ret = fb.local(I32);
    let next = fb.call(b, Callee::Func(run), vec![], Some(Place::local(ret)));
    fb.term(next, Terminator::Return(copy_local(ret)));
    pb.add(fb.finish());
    pb.p
}

/// What the program asks of an `any` for the first time is written into the running table, whose address
/// `made`, never compiled again, gives. It stays there when no longer asked for, and runs the newest code when
/// it is again.
#[test]
fn a_slot_asked_for_later_is_filled_in_place() {
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&asking(None, false, 0)).expect("load").main();
    assert_eq!(main(), -1);
    for (asks, functions) in [(Some(7), 2), (Some(8), 1), (None, 1), (Some(9), 2)] {
        let outcome = session.reload(&asking(asks, false, 0));
        assert_eq!(outcome, Ok(Reload::Swapped { functions }), "{asks:?}");
        assert_eq!(i64::from(main()), asks.unwrap_or(-1));
    }
}

/// Of two tables that are the same none is the one to fill.
#[test]
fn a_slot_of_a_table_there_is_twice_restarts() {
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&asking(None, true, 0)).expect("load").main();
    let outcome = session.reload(&asking(Some(7), true, 0));
    let reason = "the table of Pair changed".to_string();
    assert_eq!(outcome, Ok(Reload::Restart(reason)));
    assert_eq!(main(), -1);
}

/// The slot for the collection of cycles holds a number that says what the type is: filled where there was none,
/// kept where nobody asks, and never another one.
#[test]
fn a_number_in_a_slot_is_kept_and_never_another() {
    let mut session = DevSession::new(&stub_symbols());
    session.load(&asking(None, false, 0)).expect("load");
    let mut reload = |asks, cycles| session.reload(&asking(asks, false, cycles)).unwrap();
    let swapped = |functions| Reload::Swapped { functions };
    assert_eq!(reload(None, 1), swapped(0));
    assert_eq!(reload(Some(3), 1), swapped(2));
    let changed = "the table of Pair changed".to_string();
    assert_eq!(reload(Some(3), 2), Reload::Restart(changed));
    assert_eq!(reload(Some(4), 0), swapped(1));
    let changed = "the tables of some types changed".to_string();
    assert_eq!(reload(Some(4), 2), Reload::Restart(changed));
}

/// `told` reads a word of a static that names a type's glue and says something of the code (what a closure that a
/// task gets changes): nothing points at it but that code. `says`: the word; `names`: how much glue it names.
fn describing(says: u8, names: usize) -> Program {
    let mut p = program(1, 1, 1);
    let glue = p.funcs.iter().position(|f| f.symbol == "_Gdyndrop_4Pair");
    let glue = Const::Func(FuncId(glue.expect("the glue") as u32));
    let id = StaticId(p.statics.len() as u32);
    p.statics.push(StaticData {
        bytes: [[says; 8].as_slice(), &[0; 40]].concat(),
        align: 8,
        relocs: (0..names)
            .map(|i| (24 + 8 * i as u32, glue.clone()))
            .collect(),
        address_free: true,
        ..Default::default()
    });
    let mut fb = FuncBuilder::internal("says", &[], I32);
    let (at, word, ret) = (fb.local(Ptr), fb.local(I64), fb.local(I32));
    let b = fb.block();
    fb.assign(b, at, Rvalue::Use(Operand::Const(Const::Static(id), Ptr)));
    let place = Place {
        local: at,
        proj: [Proj::Deref(I64)].into(),
    };
    fb.assign(b, word, Rvalue::Use(Operand::Copy(place)));
    let low = Rvalue::Binary(BinOp::BitAnd, copy_local(word), int(0xff, I64));
    fb.assign(b, word, low);
    fb.assign(b, ret, Rvalue::Cast(copy_local(word), I32));
    fb.term(b, Terminator::Return(copy_local(ret)));
    let says = FuncId(p.funcs.len() as u32);
    p.funcs.push(fb.finish());
    // (Not by `main` itself, whose code has run.)
    let mut fb = FuncBuilder::internal("run", &[], I32);
    let ret = fb.local(I32);
    let b = fb.block();
    let next = fb.call(b, Callee::Func(says), vec![], Some(Place::local(ret)));
    fb.term(next, Terminator::Return(copy_local(ret)));
    let run = p.funcs.iter_mut().find(|f| f.symbol == "run").expect("run");
    *run = fb.finish();
    p
}

/// It is no type's table: another one is swapped in, with the code that names it and no other.
#[test]
fn a_static_that_describes_code_is_swapped_in_with_it() {
    let mut session = DevSession::new(&stub_symbols());
    let main = session.load(&describing(3, 1)).expect("load").main();
    assert_eq!(main(), 3);
    for (says, names) in [(4, 1), (4, 2), (5, 2)] {
        let outcome = session.reload(&describing(says, names));
        assert_eq!(
            outcome,
            Ok(Reload::Swapped { functions: 1 }),
            "{says}, {names}"
        );
        assert_eq!(main(), i32::from(says));
    }
    let same = session.reload(&describing(5, 2));
    assert_eq!(same, Ok(Reload::Swapped { functions: 0 }));
}
