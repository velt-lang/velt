//! Unit tests for `dropped_zeros` on hand-built VIR: a string local `s` is made, dropped the way
//! lowering drops a string that owns nothing (its three words zeroed), and then the code after
//! the drop decides whether the zeros are read.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, BlockId, Callee, Const, Linkage, Place, Program, Proj, Stmt};

/// What follows the drop (and what comes before it, for the cases that need it).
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
    /// `&s` taken after the drop.
    TakesAddress,
    /// `s.1` stored (not the whole of `s`), then `s.0` read.
    WordStoreThenRead,
    /// `(*p).1` written through a pointer to `s`.
    WritesThroughPointer,
    /// `&s` stored into a field of another local before the drop.
    AddrIntoField,
    /// `q = p` before the drop, `(*q).1` read after it.
    PointerCopyRead,
    /// A call writes its result into `s.1`.
    CallIntoPart,
    /// A call writes its result through a pointer to `s`, into `(*p).1`.
    CallThroughPointer,
    /// `s = mk()` with an unwind pad that reads `s.2`: the pad runs without the call's write.
    CallAssignsUnwindReads,
    /// `r = &(*p).2` before the drop, `*r` read after it.
    DerivedPointer,
    /// `a = addr(p)` returns the address as a `U64` before the drop; after it, `*(a as ptr)`.
    AddressAsInteger,
    /// `keep(p, &slot)` writes the address into `slot` before the drop; after it, `*slot`.
    AddressThroughOutPointer,
    /// `e.0 = p` (a copy of `&s` stored into a field) before the drop; after it, `*e.0`.
    PointerIntoField,
    /// `hold(p)`, a runtime function nothing says keeps no argument, before the drop; after it,
    /// `word()` (which could read through what `hold` kept).
    PointerToUnknownExtern,
    /// `a = (*fp)(p)` through a function pointer before the drop; after it, `*(a as ptr)`.
    IndirectCall,
    /// `q = velt_rt_str_cmp(p)`, declared here returning a pointer (a runtime function that
    /// writes nothing, so it keeps no argument), before the drop; after it, `*q`.
    PointerResult,
}

/// `f(n)`: `s = { 7, 8, 9 }`, then a drop of `s` (zeroing), then `after`. Returns a value read
/// from `s` where `after` reads it, so the interpreter shows what the zeros changed.
fn program(after: After) -> Program {
    let program = build(after);
    assert_valid(&program);
    program
}

/// `program(after)` without the validator.
fn build(after: After) -> Program {
    let mut pb = ProgramBuilder::new();
    let drop = pb.ext("velt_rt_str_drop", &[Ty::Ptr], Ty::Unit, false);
    let env = pb.agg("env", 8, 8, &[(Ty::Ptr, 0)]);
    let may_throw = pb.ext("may_throw", &[], Ty::Unit, false);
    let word = pb.ext("word", &[], Ty::U64, false);
    let hold = (after == After::PointerToUnknownExtern)
        .then(|| pb.ext("hold", &[Ty::Ptr], Ty::Unit, false));
    let cmp = (after == After::PointerResult)
        .then(|| pb.ext("velt_rt_str_cmp", &[Ty::Ptr], Ty::Ptr, false));
    // `addr(p)`: `p` as an integer; `keep(p, out)`: `*out = p`.
    let addr = {
        let mut g = FuncBuilder::new("addr", &[Ty::Ptr], Ty::U64, Linkage::Internal);
        let (p, a) = (g.param(0), g.local(Ty::U64));
        let b = g.block();
        g.assign(b, a, Rvalue::Cast(copy_local(p), Ty::U64));
        g.ret(b, copy_local(a));
        pb.add(g.finish())
    };
    // `mk()`: a string, as a call's result (VIR returns no aggregate, so the case is built
    // without the validator: the rule is the analysis's, whatever the call's result is).
    let mk = (after == After::CallAssignsUnwindReads)
        .then(|| pb.ext("mk", &[], Ty::Agg(STR_AGG), false));
    let keep = {
        let mut g = FuncBuilder::new("keep", &[Ty::Ptr, Ty::Ptr], Ty::Unit, Linkage::Internal);
        let (p, out) = (g.param(0), g.param(1));
        let b = g.block();
        g.push(
            b,
            Stmt::Assign(deref(out, Ty::Ptr), Rvalue::Use(copy_local(p))),
        );
        g.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(g.finish())
    };
    let mut f = FuncBuilder::new("f", &[Ty::I64], Ty::U64, Linkage::Export);
    let n = f.param(0);
    let s = f.local(Ty::Agg(STR_AGG));
    let p = f.local(Ty::Ptr);
    let out = f.local(Ty::U64);
    let i = f.local(Ty::I64);
    let q = f.local(Ty::Ptr);
    let slot = f.local(Ty::Ptr);
    let a = f.local(Ty::U64);
    let mut entry = f.block();
    f.assign(entry, out, Rvalue::Use(int(0, Ty::U64)));
    f.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
    f.assign(entry, p, Rvalue::AddrOf(Place::local(s)));
    let words = |v: i128| vec![int(v, Ty::U64), int(v + 1, Ty::U64), int(v + 2, Ty::U64)];
    f.assign(entry, s, Rvalue::Aggregate(STR_AGG, words(7)));
    let word_of = |l: Local, k: u32| {
        let mut w = deref(l, Ty::Agg(STR_AGG));
        w.proj.push(Proj::Field(k));
        w
    };
    match after {
        After::Escapes => {
            let e = f.local(Ty::Agg(env));
            f.assign(entry, e, Rvalue::Aggregate(env, vec![copy_local(p)]));
        }
        After::AddrIntoField => {
            let e = f.local(Ty::Agg(env));
            f.assign(entry, e, Rvalue::Aggregate(env, vec![int(0, Ty::Ptr)]));
            f.push(
                entry,
                Stmt::Assign(field(e, 0), Rvalue::AddrOf(Place::local(s))),
            );
        }
        After::PointerCopyRead => f.assign(entry, q, Rvalue::Use(copy_local(p))),
        After::DerivedPointer => f.assign(entry, q, Rvalue::AddrOf(word_of(p, 2))),
        After::AddressAsInteger => {
            entry = f.call(entry, Callee::Func(addr), vec![copy_local(p)], Some(a));
        }
        After::AddressThroughOutPointer => {
            let sp = f.local(Ty::Ptr);
            f.assign(entry, slot, Rvalue::Use(int(0, Ty::Ptr)));
            f.assign(entry, sp, Rvalue::AddrOf(Place::local(slot)));
            let args = vec![copy_local(p), copy_local(sp)];
            entry = f.call(entry, Callee::Func(keep), args, None);
        }
        After::PointerIntoField => {
            let e = f.local(Ty::Agg(env));
            f.assign(entry, e, Rvalue::Aggregate(env, vec![int(0, Ty::Ptr)]));
            f.push(entry, Stmt::Assign(field(e, 0), Rvalue::Use(copy_local(p))));
            f.assign(entry, slot, Rvalue::Use(copy_place(field(e, 0))));
        }
        After::PointerToUnknownExtern => {
            let args = vec![copy_local(p)];
            entry = f.call(entry, Callee::Extern(hold.unwrap()), args, None);
        }
        After::IndirectCall => {
            let fp = f.local(Ty::Ptr);
            f.assign(
                entry,
                fp,
                Rvalue::Use(Operand::Const(Const::Func(addr), Ty::Ptr)),
            );
            let next = f.block();
            let callee = Callee::Ptr {
                target: copy_local(fp),
                params: vec![Ty::Ptr],
                ret: Ty::U64,
            };
            let call = Terminator::Call {
                callee,
                args: vec![copy_local(p)],
                dest: Some(Place::local(a)),
                next,
                unwind: None,
            };
            f.term(entry, call);
            entry = next;
        }
        After::PointerResult => {
            let args = vec![copy_local(p)];
            entry = f.call(entry, Callee::Extern(cmp.unwrap()), args, Some(q));
        }
        _ => {}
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
    let w = f.local(Ty::U64);
    let add_read = |f: &mut FuncBuilder, tail: BlockId, from: Place| {
        f.assign(tail, w, Rvalue::Use(copy_place(from)));
        f.assign(tail, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
    };
    // A call of `callee` from `tail` whose unwind pad returns `s.k`; the block after it.
    let with_pad = |f: &mut FuncBuilder, tail: BlockId, callee, dest: Option<Place>, k: u32| {
        let pad = f.block();
        let pw = f.local(Ty::U64);
        f.assign(pad, pw, Rvalue::Use(copy_place(field(s, k))));
        f.ret(pad, copy_local(pw));
        let next = f.block();
        let (args, unwind) = (vec![], Some(pad));
        f.term(
            tail,
            Terminator::Call {
                callee,
                args,
                dest,
                next,
                unwind,
            },
        );
        next
    };
    match after {
        After::ReinitSameIteration => {
            f.assign(tail, s, Rvalue::Aggregate(STR_AGG, words(20)));
            add_read(&mut f, tail, field(s, 2));
        }
        After::ReadsWord => add_read(&mut f, tail, field(s, 1)),
        After::DropsAgain => {
            tail = f.call(tail, Callee::Extern(drop), vec![copy_local(p)], None);
        }
        After::UnwindReads => tail = with_pad(&mut f, tail, Callee::Extern(may_throw), None, 0),
        After::TakesAddress => {
            let r = f.local(Ty::Ptr);
            f.assign(tail, r, Rvalue::AddrOf(Place::local(s)));
        }
        After::WordStoreThenRead => {
            f.push(
                tail,
                Stmt::Assign(field(s, 1), Rvalue::Use(int(5, Ty::U64))),
            );
            add_read(&mut f, tail, field(s, 0));
        }
        After::WritesThroughPointer => {
            f.push(
                tail,
                Stmt::Assign(word_of(p, 1), Rvalue::Use(int(5, Ty::U64))),
            );
        }
        After::PointerCopyRead => add_read(&mut f, tail, word_of(q, 1)),
        After::CallIntoPart | After::CallThroughPointer => {
            let dest = match after {
                After::CallIntoPart => field(s, 1),
                _ => word_of(p, 1),
            };
            let next = f.block();
            let call = Terminator::Call {
                callee: Callee::Extern(word),
                args: vec![],
                dest: Some(dest),
                next,
                unwind: None,
            };
            f.term(tail, call);
            tail = next;
        }
        After::CallAssignsUnwindReads => {
            tail = with_pad(
                &mut f,
                tail,
                Callee::Extern(mk.unwrap()),
                Some(Place::local(s)),
                2,
            );
            add_read(&mut f, tail, field(s, 0));
        }
        After::DerivedPointer => add_read(&mut f, tail, deref(q, Ty::U64)),
        After::AddressAsInteger => {
            f.assign(tail, q, Rvalue::Cast(copy_local(a), Ty::Ptr));
            add_read(&mut f, tail, word_of(q, 1));
        }
        After::AddressThroughOutPointer | After::PointerIntoField => {
            add_read(&mut f, tail, word_of(slot, 1))
        }
        After::PointerToUnknownExtern => {
            let next = f.block();
            let call = Terminator::Call {
                callee: Callee::Extern(word),
                args: vec![],
                dest: Some(Place::local(w)),
                next,
                unwind: None,
            };
            f.term(tail, call);
            tail = next;
        }
        After::IndirectCall => {
            f.assign(tail, q, Rvalue::Cast(copy_local(a), Ty::Ptr));
            add_read(&mut f, tail, word_of(q, 1));
        }
        After::PointerResult => add_read(&mut f, tail, word_of(q, 1)),
        _ => {}
    }
    if looped {
        f.goto(tail, head);
    } else {
        f.goto(tail, exit);
    }
    f.ret(exit, copy_local(out));
    pb.add(f.finish());
    pb.finish()
}

/// The zero stores left in `f`.
fn zeros(p: &Program) -> usize {
    let f = p.funcs.iter().find(|f| f.symbol == "f").unwrap();
    (f.blocks.iter().flat_map(|b| &b.stmts))
        .filter(|s| zero_store(f, s).is_some())
        .count()
}

fn run_pass(after: After) -> (Program, Program, bool) {
    // The one case VIR can't express (a call's result is never an aggregate) runs unvalidated.
    let valid = after != After::CallAssignsUnwindReads;
    let p = if valid { program(after) } else { build(after) };
    let mut q = p.clone();
    let f = q.funcs.iter().position(|f| f.symbol == "f").unwrap();
    let rt = Runtime::find(&q);
    let changed = run(&rt, &mut q.funcs[f]);
    if valid {
        assert_valid(&q);
    }
    (p, q, changed)
}

/// The runtime functions of a program that has none.
fn no_runtime() -> Runtime {
    Runtime::find(&ProgramBuilder::new().finish())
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
        After::TakesAddress,
        After::WordStoreThenRead,
        After::WritesThroughPointer,
        After::AddrIntoField,
        After::PointerCopyRead,
        After::CallIntoPart,
        After::CallThroughPointer,
        After::CallAssignsUnwindReads,
        After::DerivedPointer,
        After::AddressAsInteger,
        After::AddressThroughOutPointer,
        After::PointerIntoField,
        After::PointerToUnknownExtern,
        After::IndirectCall,
        After::PointerResult,
    ] {
        let (_, q, changed) = run_pass(after);
        assert!(!changed, "{after:?}");
        assert_eq!(zeros(&q), 3, "{after:?}");
    }
    // The interpreter runs the cases whose callees it has (no unknown externs).
    for after in [
        After::ReadsWord,
        After::Escapes,
        After::LoopReadsFirst,
        After::WordStoreThenRead,
        After::PointerCopyRead,
        After::DerivedPointer,
        After::AddressAsInteger,
        After::AddressThroughOutPointer,
        After::PointerIntoField,
    ] {
        let (p, q, _) = run_pass(after);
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
    assert!(!run(&no_runtime(), &mut g));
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
    assert!(!run(&no_runtime(), &mut h));
}

/// `g()`: `n` strings, each made, read, dropped (zeroed) on the path that owns nothing and
/// handed to the runtime's drop on the other, as lowering writes `const s = \`${v}\``. `scoped`:
/// each dropped before the next is made (a block-scoped string); else all made first and dropped
/// at the end (one scope). (#4235's review: a walk to the end from each drop was quadratic, and
/// so was a pass over every block for each chunk.)
fn many_strings(n: usize, scoped: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    let drop = pb.ext("velt_rt_str_drop", &[Ty::Ptr], Ty::Unit, false);
    let mut f = FuncBuilder::new("g", &[], Ty::U64, Linkage::Export);
    let t = f.local(Ty::U64);
    let mut b = f.block();
    f.assign(b, t, Rvalue::Use(int(0, Ty::U64)));
    let mut made = vec![];
    let drop_one = |f: &mut FuncBuilder, b: BlockId, s: Local| -> BlockId {
        let (p, heap) = (f.local(Ty::Ptr), f.local(Ty::Bool));
        let word2 = copy_place(field(s, 2));
        f.assign(b, heap, bin(BinOp::Ne, word2, int(0, Ty::U64)));
        let (owns, inline, join) = (f.block(), f.block(), f.block());
        f.branch(b, heap, owns, inline);
        f.assign(owns, p, Rvalue::AddrOf(Place::local(s)));
        let after = f.call(owns, Callee::Extern(drop), vec![copy_local(p)], None);
        f.goto(after, join);
        for k in 0..3 {
            let zero = Rvalue::Use(Operand::Const(Const::Int(0), Ty::U64));
            f.push(inline, Stmt::Assign(field(s, k), zero));
        }
        f.goto(inline, join);
        join
    };
    for k in 0..n {
        let s = f.local(Ty::Agg(STR_AGG));
        let w = vec![int(k as i128, Ty::U64), int(1, Ty::U64), int(0, Ty::U64)];
        f.assign(b, s, Rvalue::Aggregate(STR_AGG, w));
        let word1 = copy_place(field(s, 1));
        f.assign(b, t, bin(BinOp::Add, copy_local(t), word1));
        if scoped {
            b = drop_one(&mut f, b, s);
        } else {
            made.push(s);
        }
    }
    for s in made {
        b = drop_one(&mut f, b, s);
    }
    f.ret(b, copy_local(t));
    pb.add(f.finish());
    pb.finish()
}

#[test]
fn many_strings_cost_the_blocks_where_they_matter() {
    // Many chunks; block-scoped and in one scope.
    let n = 5000;
    for scoped in [true, false] {
        let p = many_strings(n, scoped);
        let g = &p.funcs[0];
        let (dead, work) = dead_stores(&Runtime::find(&p), g);
        assert_eq!(dead.len(), 3 * n, "scoped {scoped}");
        // Seeds, visits, decisions and set words, all chunks: a few per block, whatever the
        // number of chunks (a pass over every block per chunk would be about 80 times the
        // blocks).
        let blocks = g.blocks.len();
        assert!(
            work <= 2 * blocks,
            "scoped {scoped}: work {work} for {blocks} blocks"
        );
    }
}

#[test]
fn a_loop_settles_in_a_few_sweeps() {
    let (p, ..) = run_pass(After::LoopReadsFirst);
    let f = p.funcs.iter().find(|f| f.symbol == "f").unwrap();
    let (dead, work) = dead_stores(&Runtime::find(&p), f);
    assert!(dead.is_empty());
    assert!(work <= 8 * f.blocks.len(), "{work}");
}

#[test]
fn blocks_are_numbered_in_reverse_postorder() {
    let p = many_strings(3, true);
    let cfg = Cfg::of(&p.funcs[0]);
    let mut sorted = cfg.rpo.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        (0..p.funcs[0].blocks.len() as u32).collect::<Vec<_>>()
    );
    // The entry first; no edge goes back, so every floor is its own number.
    assert_eq!(cfg.rpo[0], 0);
    assert_eq!(cfg.floor(5), 5);
}

#[test]
fn a_read_far_from_the_drop_settles_in_a_few_sweeps() {
    // `s` zeroed in the entry and read in the last of a chain of blocks: its liveness crosses
    // every block, which a pass in postorder carries visiting each block once.
    let n = 2000;
    let mut f = FuncBuilder::new("far", &[], Ty::U64, Linkage::Export);
    let s = f.local(Ty::Agg(STR_AGG));
    let w = f.local(Ty::U64);
    let mut b = f.block();
    let words = vec![int(1, Ty::U64), int(2, Ty::U64), int(3, Ty::U64)];
    f.assign(b, s, Rvalue::Aggregate(STR_AGG, words));
    for k in 0..3 {
        let zero = Rvalue::Use(Operand::Const(Const::Int(0), Ty::U64));
        f.push(b, Stmt::Assign(field(s, k), zero));
    }
    for _ in 0..n {
        let next = f.block();
        f.goto(b, next);
        b = next;
    }
    f.assign(b, w, Rvalue::Use(copy_place(field(s, 1))));
    f.ret(b, copy_local(w));
    let far = f.finish();
    let (dead, work) = dead_stores(&no_runtime(), &far);
    assert!(dead.is_empty());
    // Each block visited once and given a set of one word; the seeds and the decision.
    assert!(work <= 2 * far.blocks.len() + 4, "{work}");
}
