//! Unit tests for `dropped_zeros` on hand-built VIR: a string local `s` is made, dropped the way
//! lowering drops a string that owns nothing (its three words zeroed), and then the code after
//! the drop decides whether the zeros are read.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, Const, Linkage, Place, Program, Proj, Stmt};

/// What follows the drop.
#[derive(Clone, Copy, PartialEq, Debug)]
enum After {
    /// A loop: the next iteration assigns the whole of `s` before reading it.
    LoopReassigns,
    /// The function returns.
    Returns,
    /// `s.1` is read after the drop (and returned).
    ReadsWord,
    /// `velt_rt_str_drop(&s)` again: a second drop sees the zeros.
    DropsAgain,
    /// A call whose unwind pad reads `s`.
    UnwindReads,
    /// `&s` stored in an aggregate before the drop: something else may read it.
    Escapes,
    /// A loop whose next iteration reads `s.1` before assigning it.
    LoopReadsFirst,
    /// `s` assigned again later in the same iteration, then read: the zeros are never seen.
    ReinitSameIteration,
}

/// `f(n)`: `s = { 7, 8, 9 }`, then a drop of `s` (zeroing), then `after`. Returns a value read
/// from `s` where `after` reads it, so the interpreter shows what the zeros changed.
fn program(after: After) -> Program {
    let mut pb = ProgramBuilder::new();
    let drop = pb.ext("velt_rt_str_drop", &[Ty::Ptr], Ty::Unit, false);
    let env = pb.agg("env", 8, 8, &[(Ty::Ptr, 0)]);
    let may_throw = pb.ext("may_throw", &[], Ty::Unit, false);
    let mut f = FuncBuilder::new("f", &[Ty::I64], Ty::U64, Linkage::Export);
    let n = f.param(0);
    let s = f.local(Ty::Agg(STR_AGG));
    let p = f.local(Ty::Ptr);
    let out = f.local(Ty::U64);
    let i = f.local(Ty::I64);
    let entry = f.block();
    f.assign(entry, out, Rvalue::Use(int(0, Ty::U64)));
    f.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
    f.assign(entry, p, Rvalue::AddrOf(Place::local(s)));
    let words = |v: i128| vec![int(v, Ty::U64), int(v + 1, Ty::U64), int(v + 2, Ty::U64)];
    f.assign(entry, s, Rvalue::Aggregate(STR_AGG, words(7)));
    if after == After::Escapes {
        let e = f.local(Ty::Agg(env));
        f.assign(entry, e, Rvalue::Aggregate(env, vec![copy_local(p)]));
    }
    let looped = matches!(
        after,
        After::LoopReassigns | After::LoopReadsFirst | After::ReinitSameIteration
    );
    let (head, body, exit) = (f.block(), f.block(), f.block());
    f.goto(entry, head);
    // The loop head: run `n` times when looping, once otherwise.
    let c = f.local(Ty::Bool);
    f.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    f.branch(head, c, body, exit);
    if after == After::LoopReadsFirst {
        let w = f.local(Ty::U64);
        f.assign(body, w, Rvalue::Use(copy_place(field(s, 1))));
        f.assign(body, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
    }
    if after == After::LoopReassigns {
        f.assign(body, s, Rvalue::Aggregate(STR_AGG, words(7)));
    }
    let w1 = f.local(Ty::U64);
    f.assign(body, w1, Rvalue::Use(copy_place(field(s, 1))));
    f.assign(body, out, bin(BinOp::Add, copy_local(out), copy_local(w1)));
    // The drop, as lowering writes it for a string that owns nothing.
    for k in 0..3 {
        f.push(
            body,
            Stmt::Assign(
                field(s, k),
                Rvalue::Use(Operand::Const(Const::Int(0), Ty::U64)),
            ),
        );
    }
    f.assign(body, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    let mut tail = body;
    match after {
        After::ReinitSameIteration => {
            f.assign(tail, s, Rvalue::Aggregate(STR_AGG, words(20)));
            let w = f.local(Ty::U64);
            f.assign(tail, w, Rvalue::Use(copy_place(field(s, 2))));
            f.assign(tail, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
        }
        After::ReadsWord => {
            let w = f.local(Ty::U64);
            f.assign(tail, w, Rvalue::Use(copy_place(field(s, 1))));
            f.assign(tail, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
        }
        After::DropsAgain => {
            tail = f.call(tail, Callee::Extern(drop), vec![copy_local(p)], None);
        }
        After::UnwindReads => {
            let pad = f.block();
            let w = f.local(Ty::U64);
            f.assign(pad, w, Rvalue::Use(copy_place(field(s, 0))));
            f.ret(pad, copy_local(w));
            let next = f.block();
            f.term(
                tail,
                Terminator::Call {
                    callee: Callee::Extern(may_throw),
                    args: vec![],
                    dest: None,
                    next,
                    unwind: Some(pad),
                },
            );
            tail = next;
        }
        _ => {}
    }
    if looped {
        f.goto(tail, head);
    } else {
        f.goto(tail, exit);
    }
    f.ret(exit, copy_local(out));
    pb.add(f.finish());
    let program = pb.finish();
    assert_valid(&program);
    program
}

/// The zero stores left in `f`.
fn zeros(p: &Program) -> usize {
    let f = p.funcs.iter().find(|f| f.symbol == "f").unwrap();
    (f.blocks.iter().flat_map(|b| &b.stmts))
        .filter(|s| zero_store(f, s).is_some())
        .count()
}

fn run_pass(after: After) -> (Program, Program, bool) {
    let p = program(after);
    let mut q = p.clone();
    let f = q.funcs.iter().position(|f| f.symbol == "f").unwrap();
    let changed = run(&mut q.funcs[f]);
    assert_valid(&q);
    (p, q, changed)
}

fn result(p: &Program, n: u64) -> u64 {
    Interp::new(p, RecordingHost::default())
        .call_symbol("f", &[n])
        .expect("f runs")
}

#[test]
fn zeros_no_path_reads_go() {
    for after in [
        After::LoopReassigns,
        After::Returns,
        After::ReinitSameIteration,
    ] {
        let (p, q, changed) = run_pass(after);
        assert!(changed, "{after:?}");
        assert_eq!(zeros(&p), 3);
        assert_eq!(zeros(&q), 0, "{after:?}");
        for n in [0, 1, 4] {
            assert_eq!(result(&q, n), result(&p, n), "{after:?} {n}");
        }
    }
}

#[test]
fn zeros_a_path_reads_stay() {
    for after in [
        After::ReadsWord,
        After::DropsAgain,
        After::UnwindReads,
        After::Escapes,
        After::LoopReadsFirst,
    ] {
        let (p, q, changed) = run_pass(after);
        assert!(!changed, "{after:?}");
        assert_eq!(zeros(&q), 3, "{after:?}");
        assert_eq!(result(&q, 3), result(&p, 3), "{after:?}");
    }
}

#[test]
fn a_parameter_keeps_its_zeros() {
    let mut f = FuncBuilder::new("g", &[Ty::Agg(STR_AGG)], Ty::Unit, Linkage::Export);
    let s = f.param(0);
    let b = f.block();
    f.push(
        b,
        Stmt::Assign(
            field(s, 0),
            Rvalue::Use(Operand::Const(Const::Int(0), Ty::U64)),
        ),
    );
    f.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let mut g = f.finish();
    assert!(!run(&mut g));
}

#[test]
fn a_string_reached_through_a_pointer_keeps_its_zeros() {
    // An async function's locals live in its frame, reached through a pointer: `(*frame).0.k = 0`
    // is no local's word, whatever reads it after an `await`.
    let mut f = FuncBuilder::new("h", &[Ty::Ptr], Ty::Unit, Linkage::Export);
    let frame = f.param(0);
    let b = f.block();
    let mut word = deref(frame, Ty::Agg(STR_AGG));
    word.proj.push(Proj::Field(1));
    f.push(
        b,
        Stmt::Assign(word, Rvalue::Use(Operand::Const(Const::Int(0), Ty::U64))),
    );
    f.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let mut h = f.finish();
    assert!(!run(&mut h));
}
