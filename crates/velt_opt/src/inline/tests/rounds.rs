//! What a caller remembers across the pipeline's rounds of inlining: the calls an inlined body
//! brought into its loops, of a callee with a loop of its own, keep the nested limit
//! (`Budget::brought`, #4336).

use super::*;
use velt_vir::vir::{BlockId, Local};

/// Internal `name(x)` running a loop whose body calls each of `callees` twice.
fn looping_named(name: &str, callees: &[FuncId]) -> Function {
    let mut fb = FuncBuilder::new(name, &[Ty::I64], Ty::I64, Linkage::Internal);
    let acc = fb.param(0);
    let more = fb.local(Ty::Bool);
    let (entry, head, body, exit) = (fb.block(), fb.block(), fb.block(), fb.block());
    fb.goto(entry, head);
    fb.assign(
        head,
        more,
        bin(BinOp::Lt, copy_local(acc), int(100, Ty::I64)),
    );
    fb.branch(head, more, body, exit);
    let mut b = body;
    for &c in callees {
        for _ in 0..2 {
            b = fb.call(b, Callee::Func(c), vec![copy_local(acc)], Some(acc));
        }
    }
    fb.goto(b, head);
    fb.ret(exit, copy_local(acc));
    fb.finish()
}

/// Internal `name(x)`: a loop `while (x < 1000) x = x + 1 + 1 + …` with `adds` statements.
fn looping_adder(name: &str, adds: usize) -> Function {
    let mut fb = FuncBuilder::new(name, &[Ty::I64], Ty::I64, Linkage::Internal);
    let x = fb.param(0);
    let more = fb.local(Ty::Bool);
    let (entry, head, body, exit) = (fb.block(), fb.block(), fb.block(), fb.block());
    fb.goto(entry, head);
    fb.assign(
        head,
        more,
        bin(BinOp::Lt, copy_local(x), int(1000, Ty::I64)),
    );
    fb.branch(head, more, body, exit);
    for _ in 0..adds {
        fb.assign(body, x, bin(BinOp::Add, copy_local(x), int(1, Ty::I64)));
    }
    fb.goto(body, head);
    fb.ret(exit, copy_local(x));
    fb.finish()
}

/// `leaf` (with a loop of its own when `looping`), past `NESTED_LOOP_COST`, called by `outer`
/// (and elsewhere), whose calls `loop_fn`'s loop makes: the program and the ids of `leaf` and
/// `loop_fn`.
fn brought_into_a_loop(
    looping: bool,
    loop_fn: impl FnOnce(FuncId) -> Function,
) -> (Program, FuncId, FuncId) {
    let mut pb = ProgramBuilder::new();
    let size = NESTED_LOOP_COST as usize + 50;
    let leaf = match looping {
        true => pb.add(looping_adder("leaf", size)),
        false => pb.add(adder("leaf", size, Linkage::Internal)),
    };
    let outer = pb.add(caller_named("outer", &[leaf], 1, Linkage::Internal));
    pb.add(caller_named("other", &[leaf], 1, Linkage::Export));
    let looping = pb.add(loop_fn(outer));
    (pb.finish(), leaf, looping)
}

/// Rounds of inlining with one budget, as the pipeline runs them; returns what each left
/// `func` calling `leaf`.
fn calls_per_round(p: &mut Program, func: FuncId, leaf: FuncId) -> Vec<usize> {
    let mut budget = Budget::for_program(p);
    let mut calls = vec![];
    for _ in 0..2 {
        run(p, &mut budget, crate::Served::default());
        assert_valid(p);
        calls.push(calls_to(&p.funcs[func.0 as usize], leaf));
    }
    calls
}

#[test]
fn a_call_brought_into_a_loop_keeps_the_nested_limit_in_later_rounds() {
    // Round one inlines `outer` into the loop and keeps the calls of `leaf` it brings. In round
    // two those blocks are the caller's own: the caller remembers the calls came with `outer`,
    // and `leaf` does its work in its own loop.
    let (mut p, leaf, looping) = brought_into_a_loop(true, |outer| looping_caller(&[outer]));
    assert_eq!(calls_per_round(&mut p, looping, leaf), [2, 2]);
}

#[test]
fn the_loop_s_own_calls_keep_the_loop_limit_in_the_same_round() {
    // The loop calls `leaf` itself too, after `outer`: in the round that brings `leaf`'s calls
    // with `outer`, the blocks tell them apart, and the loop's own two calls are inlined.
    let (mut p, leaf, looping) =
        brought_into_a_loop(true, |outer| looping_caller(&[outer, FuncId(0)]));
    assert_eq!(p.funcs[leaf.0 as usize].symbol, "leaf");
    let mut budget = Budget::for_program(&p);
    run(&mut p, &mut budget, crate::Served::default());
    assert_eq!(calls_to(&p.funcs[looping.0 as usize], leaf), 2);
}

#[test]
fn a_brought_callee_without_a_loop_is_a_step_of_the_loop_in_later_rounds() {
    // As above, but `leaf` has no loop: a step of the caller's loop, inlined in round two at the
    // loop limit (a `pow` hook's `jsPow`).
    let (mut p, leaf, looping) = brought_into_a_loop(false, |outer| looping_caller(&[outer]));
    assert_eq!(calls_per_round(&mut p, looping, leaf), [2, 0]);
}

#[test]
fn a_caller_inherits_what_came_into_its_callee_s_loops() {
    // `inner`'s loop gets `leaf`'s calls with `outer`; `inner`, called once, is inlined into
    // `top` (not in a loop, so not scanned). In round two the loop is `top`'s: it remembers what
    // came into `inner`'s.
    let (mut p, leaf, inner) = brought_into_a_loop(true, |outer| looping_named("inner", &[outer]));
    let top = FuncId(p.funcs.len() as u32);
    p.funcs
        .push(caller_named("top", &[inner], 1, Linkage::Export));
    assert_eq!(calls_per_round(&mut p, top, leaf), [2, 2]);
    assert_eq!(calls_to(&p.funcs[top.0 as usize], inner), 0, "called once");
}

/// `brought_into_a_loop` with a looping `leaf`, whose call in `outer` passes `arg` (made in
/// `outer`'s block by `make`, from `outer`'s param).
fn brought_with(
    make: impl FnOnce(&mut FuncBuilder, BlockId, Local) -> Operand,
) -> (Program, FuncId, FuncId) {
    let mut pb = ProgramBuilder::new();
    let leaf = pb.add(looping_adder("leaf", NESTED_LOOP_COST as usize + 50));
    let mut fb = FuncBuilder::new("outer", &[Ty::I64], Ty::I64, Linkage::Internal);
    let acc = fb.param(0);
    let b = fb.block();
    let arg = make(&mut fb, b, acc);
    let b = fb.call(b, Callee::Func(leaf), vec![arg], Some(acc));
    fb.ret(b, copy_local(acc));
    let outer = pb.add(fb.finish());
    pb.add(caller_named("other", &[leaf], 1, Linkage::Export));
    let looping = pb.add(looping_caller(&[outer]));
    (pb.finish(), leaf, looping)
}

#[test]
fn a_brought_call_passing_a_constant_takes_the_loop_limit_in_later_rounds() {
    // `outer` passes `leaf` a constant (`mapWide`'s `upper`): inlined into the loop, `leaf`
    // folds its tests of it, so round two takes the brought calls at the loop limit.
    let (mut p, leaf, looping) = brought_with(|_, _, _| int(7, Ty::I64));
    assert_eq!(calls_per_round(&mut p, looping, leaf), [2, 0]);
}

#[test]
fn a_brought_call_passing_a_local_holding_a_constant_takes_the_loop_limit_in_later_rounds() {
    // The same through a local every assignment of which is a constant.
    let (mut p, leaf, looping) = brought_with(|fb, b, _| {
        let k = fb.local(Ty::I64);
        fb.assign(b, k, Rvalue::Use(int(7, Ty::I64)));
        copy_local(k)
    });
    assert_eq!(calls_per_round(&mut p, looping, leaf), [2, 0]);
}

#[test]
fn a_brought_call_passing_a_local_that_starts_as_a_constant_keeps_the_nested_limit() {
    // `k = 0; k = k + x`: a value the loop computes, not a constant.
    let (mut p, leaf, looping) = brought_with(|fb, b, acc| {
        let k = fb.local(Ty::I64);
        fb.assign(b, k, Rvalue::Use(int(0, Ty::I64)));
        fb.assign(b, k, bin(BinOp::Add, copy_local(k), copy_local(acc)));
        copy_local(k)
    });
    assert_eq!(calls_per_round(&mut p, looping, leaf), [2, 2]);
}
