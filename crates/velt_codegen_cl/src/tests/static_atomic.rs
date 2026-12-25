//! A static atomic's word (`StaticData::mutable`) in a `velt dev` session: every version uses
//! the session's one word per constant, so a swap keeps its value. A process static's word
//! (a named one the host's symbol table defines) is the host's.

use velt_vir::atomic::{AtomicCall, Order, Rmw};
use velt_vir::vir::{Callee, Const, Operand, Place, Program, Rvalue, StaticData, Terminator};

use super::jit::{call_capturing, stub_symbols};
use super::{copy_local, FuncBuilder, ProgramBuilder};
use crate::{DevSession, Reload};

/// A `velt dev` program with a static atomic (id 77, starting at 1): `bump` adds 1 to it, and
/// `answer` returns its value plus `value`; `main` calls both and prints the answer.
pub(super) fn dev_program(value: i64, helper: bool) -> Program {
    named_program(value, helper, None)
}

/// [`dev_program`], its static atomic named `symbol` where given (as std's process statics are).
pub(super) fn named_program(value: i64, helper: bool, symbol: Option<&str>) -> Program {
    use velt_vir::vir::{BinOp, Ty::*};
    let (mut pb, rt) = ProgramBuilder::new();
    let add = AtomicCall::Rmw {
        op: Rmw::Add,
        bits: 64,
        order: Order::SeqCst,
    };
    let load = AtomicCall::Load {
        bits: 64,
        order: Order::SeqCst,
    };
    let add = pb.ext(&add.symbol(), &[Ptr, U64], U64, false);
    let load = pb.ext(&load.symbol(), &[Ptr], U64, false);
    pb.p.statics.push(StaticData {
        bytes: 1u64.to_le_bytes().to_vec(),
        align: 8,
        relocs: vec![],
        mutable: Some(77),
        symbol: symbol.map(str::to_string),
        linkage: match symbol {
            Some(_) => velt_vir::vir::Linkage::Export,
            None => velt_vir::vir::Linkage::Internal,
        },
        ..Default::default()
    });
    let word = Operand::Const(Const::Static(velt_vir::vir::StaticId(0)), Ptr);
    // A function inserted first in the second version, shifting every `FuncId`.
    if helper {
        let mut fb = FuncBuilder::internal("helper", &[], I64);
        let b = fb.block();
        fb.term(b, Terminator::Return(super::int(1, I64)));
        pb.add(fb.finish());
    }
    let unit = || Terminator::Return(Operand::Const(Const::Unit, Unit));
    let mut fb = FuncBuilder::internal("bump", &[], Unit);
    let old = fb.local(U64);
    let b = fb.block();
    let args = vec![word.clone(), super::int(1, U64)];
    let b = fb.call(b, Callee::Extern(add), args, Some(Place::local(old)));
    fb.term(b, unit());
    let bump = pb.add(fb.finish());
    let mut fb = FuncBuilder::internal("answer", &[], I64);
    let (w, r) = (fb.local(U64), fb.local(I64));
    let b = fb.block();
    let b = fb.call(b, Callee::Extern(load), vec![word], Some(Place::local(w)));
    fb.assign(b, r, Rvalue::Cast(copy_local(w), I64));
    let sum = Rvalue::Binary(BinOp::Add, copy_local(r), super::int(value.into(), I64));
    fb.assign(b, r, sum);
    fb.term(b, Terminator::Return(copy_local(r)));
    let answer = pb.add(fb.finish());
    let mut fb = FuncBuilder::internal("main", &[], Unit);
    let got = fb.local(I64);
    let b = fb.block();
    let b = fb.call(b, Callee::Func(bump), vec![], None);
    let b = fb.call(b, Callee::Func(answer), vec![], Some(Place::local(got)));
    let mut out = super::Out {
        fb: &mut fb,
        rt: &rt,
        cur: b,
    };
    out.line(copy_local(got), I64);
    let cur = out.cur;
    fb.term(cur, unit());
    let main = pb.add(fb.finish());
    let (mut fb, b) = super::main_fb();
    let cur = fb.call(b, Callee::Func(main), vec![], None);
    pb.add(super::finish_main(fb, cur, 0));
    pb.p
}

/// After `answer` alone is swapped, the first version's `bump` and the new `answer` change and
/// read the same word (3 + 200, not the new version's starting 1 + 200), also when the swap
/// shifts every function id; later versions keep it too.
#[test]
fn hot_swap_keeps_one_word_per_constant() {
    for helper in [false, true] {
        let mut session = DevSession::new(&stub_symbols());
        let loaded = session.load(&dev_program(100, false)).expect("load v1");
        assert_eq!(call_capturing(loaded.main()), (0, "102\n".to_string()));
        let outcome = session.reload(&dev_program(200, helper)).expect("reload");
        assert!(matches!(outcome, Reload::Swapped { .. }), "{outcome:?}");
        assert_eq!(call_capturing(loaded.main()), (0, "203\n".to_string()));
        for v in [300, 400, 500] {
            session.reload(&dev_program(v, helper)).expect("reload");
        }
        assert_eq!(call_capturing(loaded.main()), (0, "504\n".to_string()));
    }
}

/// The word outlives the session: `velt dev` drops its session when the reload channel closes,
/// while the program still runs. Whatever is allocated after the drop does not take the word's
/// place (the allocations below would, word by word, if the session freed it).
#[test]
fn a_dropped_session_leaves_the_word_to_its_code() {
    let mut session = DevSession::new(&stub_symbols());
    let loaded = session.load(&dev_program(100, false)).expect("load");
    assert_eq!(call_capturing(loaded.main()), (0, "102\n".to_string()));
    drop(session);
    let others: Vec<Box<u64>> = (0..100_000).map(|_| Box::new(5_000_000)).collect();
    assert_eq!(call_capturing(loaded.main()), (0, "103\n".to_string()));
    drop(others);
}

/// A process static's word, which the host defines (veltc `dev/process_statics.rs`).
static HOST_WORD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A static atomic named by a symbol of the host's table is the host's word, set to the program's
/// starting value at the load, which every version (and std's hook libraries, which import it from
/// the host) changes and reads: a store of the host's shows in the program, before and after a
/// swap, and the program's bumps show in the host's word.
#[test]
fn a_process_static_is_the_hosts_word() {
    use std::sync::atomic::Ordering::SeqCst;
    let symbol = "velt_process_test_word";
    HOST_WORD.store(40, SeqCst);
    let mut symbols = stub_symbols().to_vec();
    symbols.push((
        symbol,
        &HOST_WORD as *const std::sync::atomic::AtomicU64 as *const u8,
    ));
    let mut session = DevSession::new(&symbols);
    let loaded = session
        .load(&named_program(100, false, Some(symbol)))
        .expect("load v1");
    assert_eq!(call_capturing(loaded.main()), (0, "102\n".to_string()));
    assert_eq!(HOST_WORD.load(SeqCst), 2);
    HOST_WORD.store(10, SeqCst);
    assert_eq!(call_capturing(loaded.main()), (0, "111\n".to_string()));
    let outcome = session
        .reload(&named_program(200, true, Some(symbol)))
        .expect("reload");
    assert!(matches!(outcome, Reload::Swapped { .. }), "{outcome:?}");
    assert_eq!(HOST_WORD.load(SeqCst), 11);
    HOST_WORD.store(20, SeqCst);
    assert_eq!(call_capturing(loaded.main()), (0, "221\n".to_string()));
    assert_eq!(HOST_WORD.load(SeqCst), 21);
}
