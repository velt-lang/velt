//! The bodies of functions nothing calls any more go at the end of a round (`dead_funcs::drop_bodies`).

use velt_vir::vir::{
    BinOp, Callee, Const, FuncId, Function, Linkage, Operand, Program, Rvalue, Ty,
};

use crate::callgraph::direct_calls;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use crate::{const_fields, dead_funcs, inline, rounds, PassTimings, Served};

/// A function that calls `calls` and takes the address of `takes`.
fn func(name: &str, linkage: Linkage, calls: &[u32], takes: &[u32]) -> Function {
    let mut fb = FuncBuilder::new(name, &[], Ty::Unit, linkage);
    let p = fb.local(Ty::Ptr);
    let mut b = fb.block();
    for &f in takes {
        let address = Operand::Const(Const::Func(FuncId(f)), Ty::Ptr);
        fb.assign(b, p, Rvalue::Use(address));
    }
    for &f in calls {
        b = fb.call(b, Callee::Func(FuncId(f)), vec![], None);
    }
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    fb.finish()
}

fn drop_bodies(p: &mut Program) {
    let live = dead_funcs::live_functions(p);
    dead_funcs::drop_bodies(p, &live);
}

#[test]
fn what_is_still_reached_keeps_its_body() {
    use Linkage::{Export, Internal};
    let mut pb = ProgramBuilder::new();
    let funcs: [(&str, Linkage, &[u32], &[u32]); 9] = [
        ("main", Export, &[2], &[3]),
        ("exported and not called", Export, &[], &[]),
        ("called", Internal, &[], &[]),
        // A task that is spawned, a callback.
        ("address taken", Internal, &[4], &[]),
        ("called by one whose address is taken", Internal, &[], &[]),
        ("in a vtable", Internal, &[6], &[]),
        ("drop glue one in a vtable calls", Internal, &[], &[]),
        ("dead", Internal, &[8, 2], &[]),
        ("called by a dead one, and itself", Internal, &[8], &[7]),
    ];
    for (name, linkage, calls, takes) in funcs {
        pb.add(func(name, linkage, calls, takes));
    }
    pb.stat_with(&[0; 8], 8, vec![(0, Const::Func(FuncId(5)))]);
    let mut p = pb.finish();
    drop_bodies(&mut p);
    let gone: Vec<_> = (p.funcs.iter().filter(|f| !f.has_body()))
        .map(|f| f.symbol.as_str())
        .collect();
    assert_eq!(gone, ["dead", "called by a dead one, and itself"]);
    assert_eq!(p.funcs.len(), 9, "the numbers stay");
    assert!(dead_funcs::run(&mut p));
    assert_eq!(p.funcs.len(), 7);
    assert_valid(&p);
}

/// With std's checking allocator, `heap_calls` puts `heapExit` in the place of every call of `endProcess` once
/// the rounds are done. No call names it before.
#[test]
fn the_check_at_exit_keeps_its_body_while_a_program_can_exit() {
    let left = |main_calls: &[u32]| {
        let exit = velt_vir::mangle::mangle(velt_common::std_hook!(process_exit));
        let check = velt_vir::mangle::mangle(velt_common::std_hook!(heap_exit));
        let mut pb = ProgramBuilder::new();
        pb.add(func("main", Linkage::Export, main_calls, &[]));
        pb.add(func(&exit, Linkage::Internal, &[], &[]));
        pb.add(func(&check, Linkage::Internal, &[3], &[]));
        pb.add(func("called by the check", Linkage::Internal, &[], &[]));
        let mut p = pb.finish();
        drop_bodies(&mut p);
        p.funcs.iter().map(|f| f.has_body()).collect::<Vec<_>>()
    };
    assert_eq!(left(&[1]), [true; 4]);
    assert_eq!(left(&[]), [true, false, false, false]);
}

/// A clone of what a dropped function called counts its call too, and a clone of that clone.
#[test]
fn a_clone_of_what_a_dropped_function_called_is_not_called_once() {
    let mut pb = ProgramBuilder::new();
    pb.add(func("main", Linkage::Export, &[2, 3, 4], &[]));
    pb.add(func("dead", Linkage::Internal, &[2], &[]));
    for name in [
        "called",
        "clone",
        "clone of the clone",
        "other",
        "clone of the other",
    ] {
        pb.add(func(name, Linkage::Internal, &[], &[]));
    }
    let p = pb.finish();
    let mut budget = inline::Budget::for_program(&p);
    let live = dead_funcs::live_functions(&p);
    budget.note_dropped(&p, &live, &p.funcs[..]);
    let id = FuncId;
    budget.note_clones([(id(2), id(3)), (id(3), id(4)), (id(5), id(6))].into_iter());
    assert_eq!(budget.dropped_calls(), [id(2), id(3), id(4)]);
}

#[test]
fn one_put_away_loses_its_body_too() {
    let mut pb = ProgramBuilder::new();
    pb.add(func("main", Linkage::Export, &[], &[]));
    pb.add(func("dead", Linkage::Internal, &[], &[]));
    let mut p = pb.finish();
    p.funcs[1].pack();
    drop_bodies(&mut p);
    assert!(p.funcs[0].has_body() && !p.funcs[1].has_body());
}

/// `shared` is too large to be copied to two callers. One of them is dead after the first round, but its
/// call still counts in the second: `shared` stays a call.
#[test]
fn what_a_dropped_function_called_is_not_called_once() {
    let mut fb = FuncBuilder::internal("shared", &[Ty::I64], Ty::I64);
    let x = fb.param(0);
    let b = fb.block();
    for _ in 0..400 {
        fb.assign(b, x, bin(BinOp::Mul, copy_local(x), copy_local(x)));
    }
    fb.ret(b, copy_local(x));
    let caller = |name: &str, linkage| {
        let mut fb = FuncBuilder::new(name, &[Ty::I64], Ty::I64, linkage);
        let x = fb.param(0);
        let b = fb.block();
        let b = fb.call(b, Callee::Func(FuncId(0)), vec![copy_local(x)], Some(x));
        fb.ret(b, copy_local(x));
        fb.finish()
    };
    let mut pb = ProgramBuilder::new();
    pb.add(fb.finish());
    pb.add(caller("main", Linkage::Export));
    pb.add(caller("dead", Linkage::Internal));
    let mut p = pb.finish();
    let mut budget = inline::Budget::for_program(&p);
    let mut specs = const_fields::Specializations::default();
    let mut round = |p: &mut Program| {
        let state = (&mut budget, &mut specs);
        rounds::speed_round(
            p,
            state,
            Served::default(),
            (false, true),
            &mut PassTimings::default(),
        );
        direct_calls(&p.funcs[1]).count()
    };
    assert_eq!(round(&mut p), 1);
    assert!(!p.funcs[2].has_body());
    assert_eq!(round(&mut p), 1);
}
