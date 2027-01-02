//! Unit tests for copying the loops around appends, on hand-built VIR run in the interpreter
//! before and after the pass.

use super::*;
use crate::interp::{Arg, Interp, RecordingHost};
use crate::invariant_reads::natural_loops;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, FuncId, Local, Operand, Program, Rvalue, Ty};

/// `_Garray_append_t(v)`: reports `v` through the extern `note`, so a run's appends show.
fn append_fn(pb: &mut ProgramBuilder) -> FuncId {
    let note = pb.ext("note", &[Ty::U64], Ty::Unit, false);
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::U64], Ty::Unit);
    let b = fb.block();
    let next = fb.call(b, Callee::Extern(note), vec![copy_local(fb.param(0))], None);
    fb.ret(next, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
    pb.add(fb.finish())
}

/// `main(n, m, inner)`: `for i < n { if i % m == 0 { append(i) } if i % m == 1 { append(i +
/// 1000) } s = s * 3 + i; for j < inner { s += j } }`, returning `s`. With `outer`, all of it runs `n` times in a loop around it (the
/// index `k * n + i` deciding the appends), with `s ^= k` after each run of the middle loop.
/// Returns the program and the middle loop's head.
fn program(outer: bool) -> (Program, usize) {
    padded(outer, 0)
}

/// [`program`] with `pad` more statements in an iteration, after its appends.
fn padded(outer: bool, pad: usize) -> (Program, usize) {
    let mut pb = ProgramBuilder::new();
    let append = append_fn(&mut pb);
    let u = Ty::U64;
    let mut fb = FuncBuilder::export("main", &[u, u, u], u);
    let (n, m, inner) = (fb.param(0), fb.param(1), fb.param(2));
    let [i, j, k, s, x, r] = [(); 6].map(|_| fb.local(u));
    let c = fb.local(Ty::Bool);
    let [b0, oh, ob, head, body, app, mid, app2, join, ih, ib, latch, olatch, exit] =
        [(); 14].map(|_| fb.block());
    let add = |a: Local, b: Operand| bin(BinOp::Add, copy_local(a), b);
    fb.assign(b0, s, Rvalue::Use(int(0, u)));
    fb.assign(b0, k, Rvalue::Use(int(0, u)));
    fb.goto(b0, if outer { oh } else { ob });
    // The outer loop (only with `outer`).
    fb.assign(oh, c, bin(BinOp::Lt, copy_local(k), copy_local(n)));
    fb.branch(oh, c, ob, exit);
    fb.assign(ob, i, Rvalue::Use(int(0, u)));
    fb.goto(ob, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, if outer { olatch } else { exit });
    fb.assign(body, x, bin(BinOp::Mul, copy_local(k), copy_local(n)));
    fb.assign(body, x, add(x, copy_local(i)));
    fb.assign(body, r, bin(BinOp::Rem, copy_local(x), copy_local(m)));
    fb.assign(body, c, bin(BinOp::Eq, copy_local(r), int(0, u)));
    fb.branch(body, c, app, mid);
    let after = fb.call(app, Callee::Func(append), vec![copy_local(x)], None);
    fb.goto(after, mid);
    fb.assign(mid, c, bin(BinOp::Eq, copy_local(r), int(1, u)));
    fb.branch(mid, c, app2, join);
    fb.assign(app2, x, add(x, int(1000, u)));
    let after = fb.call(app2, Callee::Func(append), vec![copy_local(x)], None);
    fb.goto(after, join);
    fb.assign(join, s, bin(BinOp::Mul, copy_local(s), int(3, u)));
    fb.assign(join, s, add(s, copy_local(i)));
    for p in 0..pad {
        fb.assign(join, s, add(s, int(p as i128, u)));
    }
    fb.assign(join, j, Rvalue::Use(int(0, u)));
    fb.goto(join, ih);
    fb.assign(ih, c, bin(BinOp::Lt, copy_local(j), copy_local(inner)));
    fb.branch(ih, c, ib, latch);
    fb.assign(ib, s, add(s, copy_local(j)));
    fb.assign(ib, j, add(j, int(1, u)));
    fb.goto(ib, ih);
    fb.assign(latch, i, add(i, int(1, u)));
    fb.goto(latch, head);
    fb.assign(olatch, s, bin(BinOp::BitXor, copy_local(s), copy_local(k)));
    fb.assign(olatch, k, add(k, int(1, u)));
    fb.goto(olatch, oh);
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    (pb.finish(), head.0 as usize)
}

/// `main`'s result and the values its appends reported.
fn run_main(p: &Program, args: [u64; 3]) -> (u64, Vec<u64>) {
    let mut interp = Interp::new(p, RecordingHost::default());
    let s = interp.call_symbol("main", &args).expect("main runs");
    let notes = (interp.host.calls.iter())
        .map(|c| match c.args[..] {
            [Arg::Bits(v)] => v,
            _ => panic!("note takes one number"),
        })
        .collect();
    (s, notes)
}

/// Run the pass on `main`; returns whether it changed it.
fn optimize(p: &mut Program) -> bool {
    let appends = appends(&p.funcs);
    let main = p.funcs.len() - 1;
    // `invariant_reads` not told of the appends: no loop is a detour, so these test the copies.
    let (aggs, externs) = (p.aggs.clone(), p.externs.clone());
    let kinds = crate::invariant_reads::Kinds::of(&aggs, &externs);
    let changed = run(&appends, (&aggs, &kinds), &mut p.funcs[main]);
    assert_valid(p);
    changed
}

/// The calls in the natural loop of `main` whose head is `head`, which must still be one.
fn calls_in_loop(p: &Program, head: usize) -> usize {
    let f = p.funcs.last().expect("main");
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let loops = natural_loops(f, &preds, &doms).expect("the loops stay natural");
    let lp = (loops.iter().find(|l| l.head == head)).expect("the loop is still one");
    (f.blocks.iter().enumerate())
        .filter(|(b, block)| lp.body[*b] && matches!(block.term, Terminator::Call { .. }))
        .count()
}

const RUNS: [[u64; 3]; 7] = [
    [0, 1, 2],
    [5, 1, 0],
    [5, 1, 3],
    [7, 3, 2],
    [9, 4, 1],
    [6, 100, 2],
    [4, 2, 4],
];

#[test]
fn an_append_in_a_loop_leaves_the_loop_and_the_run_is_the_same() {
    for outer in [false, true] {
        let (mut p, head) = program(outer);
        let before: Vec<_> = RUNS.iter().map(|&a| run_main(&p, a)).collect();
        assert_eq!(
            calls_in_loop(&p, head),
            2,
            "the appends are in the loop at first"
        );
        assert!(optimize(&mut p));
        assert_eq!(calls_in_loop(&p, head), 0, "outer: {outer}");
        let calls = count_calls(p.funcs.last().expect("main"));
        assert_eq!(
            calls, 3,
            "both in the loop's copy, the second in the rest of its iteration (outer: {outer})"
        );
        for (args, before) in RUNS.iter().zip(before) {
            assert_eq!(run_main(&p, *args), before, "{args:?} (outer: {outer})");
        }
    }
}

#[test]
fn appends_every_iteration_and_never() {
    // Every iteration appends (m = 1), or only the first two do (m past n * n).
    let (mut p, _) = program(true);
    let runs = [[8, 1, 2], [8, 65, 2], [3, 1, 5]];
    let before: Vec<_> = runs.iter().map(|&a| run_main(&p, a)).collect();
    assert!(optimize(&mut p));
    for (args, before) in runs.iter().zip(before) {
        assert_eq!(run_main(&p, *args), before, "{args:?}");
    }
    assert_eq!(run_main(&p, [3, 1, 0]).1, (0..9).collect::<Vec<_>>());
    assert_eq!(run_main(&p, [8, 65, 2]).1, vec![0, 1001]);
}

#[test]
fn a_function_without_appends_in_loops_is_left_alone() {
    let mut pb = ProgramBuilder::new();
    let append = append_fn(&mut pb);
    let mut fb = FuncBuilder::export("main", &[Ty::U64, Ty::U64, Ty::U64], Ty::U64);
    let b = fb.block();
    let next = fb.call(b, Callee::Func(append), vec![copy_local(fb.param(0))], None);
    fb.ret(next, copy_local(fb.param(1)));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let before = format!("{:?}", p.funcs);
    assert!(!optimize(&mut p), "an append outside every loop stays");
    assert_eq!(format!("{:?}", p.funcs), before);
    let (mut p, _) = program(false);
    let none = vec![false; p.funcs.len()];
    let main = p.funcs.len() - 1;
    let (aggs, externs) = (p.aggs.clone(), p.externs.clone());
    let kinds = crate::invariant_reads::Kinds::of(&aggs, &externs);
    assert!(
        !run(&none, (&aggs, &kinds), &mut p.funcs[main]),
        "no function is an append"
    );
}

/// Whether some block of `main` runs both after an append and without one, each way followed
/// from where it starts to the block `stop` at most.
fn appends_come_back(p: &Program, stop: Option<usize>) -> bool {
    let f = p.funcs.last().expect("main");
    let calls = |b: usize| matches!(f.blocks[b].term, Terminator::Call { .. });
    let reach = |mut work: Vec<usize>, through_calls: bool| {
        let mut seen = vec![false; f.blocks.len()];
        while let Some(b) = work.pop() {
            if (calls(b) && !through_calls) || std::mem::replace(&mut seen[b], true) {
                continue;
            }
            let next = successors(&f.blocks[b].term);
            work.extend((next.iter().map(|t| t.0 as usize)).filter(|&t| Some(t) != stop));
        }
        seen
    };
    let after = (0..f.blocks.len()).filter(|&b| calls(b));
    let after = after.flat_map(|b| successors(&f.blocks[b].term));
    let after: Vec<usize> = after.map(|t| t.0 as usize).collect();
    let after = reach(after, true);
    let without = reach(stop.into_iter().chain([0]).collect(), false);
    after.iter().zip(&without).any(|(a, b)| *a && *b)
}

#[test]
fn a_loop_too_large_to_copy_runs_the_rest_of_an_iteration_in_a_copy() {
    // The loop and the rest of its iteration are over the budget, the rest alone is not.
    for outer in [false, true] {
        let (mut p, head) = padded(outer, MAX_COPIED * 3 / 4);
        let before: Vec<_> = RUNS.iter().map(|&a| run_main(&p, a)).collect();
        assert!(appends_come_back(&p, Some(head)));
        assert!(optimize(&mut p));
        assert!(!appends_come_back(&p, Some(head)), "outer: {outer}");
        calls_in_loop(&p, head);
        for (args, before) in RUNS.iter().zip(before) {
            assert_eq!(run_main(&p, *args), before, "{args:?} (outer: {outer})");
        }
    }
    // The rest of an iteration past its own limit stays as it is.
    let (mut p, _) = padded(false, MAX_REST + 1);
    assert!(!optimize(&mut p));
}

#[test]
fn an_append_in_the_head_of_a_large_loop_is_no_rest_of_an_iteration() {
    // `do { append(i); if second { append(s) } s += 1 (many times); i += 1 } while (i < n)`: the
    // loop's head is the block of the first append.
    for second in [true, false] {
        let mut pb = ProgramBuilder::new();
        let append = append_fn(&mut pb);
        let u = Ty::U64;
        let mut fb = FuncBuilder::export("main", &[u, u, u], u);
        let (n, s) = (fb.param(0), fb.param(1));
        let (i, c) = (fb.local(u), fb.local(Ty::Bool));
        let add = |a: Local| bin(BinOp::Add, copy_local(a), int(1, u));
        let [b0, head, exit] = [(); 3].map(|_| fb.block());
        fb.assign(b0, i, Rvalue::Use(int(0, u)));
        fb.goto(b0, head);
        let mut b = fb.call(head, Callee::Func(append), vec![copy_local(i)], None);
        if second {
            b = fb.call(b, Callee::Func(append), vec![copy_local(s)], None);
        }
        for _ in 0..MAX_COPIED * 3 / 4 {
            fb.assign(b, s, add(s));
        }
        fb.assign(b, i, add(i));
        fb.assign(b, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
        fb.branch(b, c, head, exit);
        fb.ret(exit, copy_local(s));
        pb.add(fb.finish());
        let mut p = pb.finish();
        let before: Vec<_> = [1, 3].map(|n| run_main(&p, [n, 5, 0])).into();
        // Alone it starts its iteration over in a copy of the whole loop, which fits then.
        assert!(optimize(&mut p));
        for (n, before) in [1, 3].into_iter().zip(before) {
            assert_eq!(run_main(&p, [n, 5, 0]), before, "n = {n}");
        }
    }
}

/// `main(a, b, c)`: `if a == 0 { append(b) } if b == 0 { append(c) } c = c + 1 (`pad` times);
/// return c`, in no loop.
fn straight(pad: usize) -> Program {
    let mut pb = ProgramBuilder::new();
    let append = append_fn(&mut pb);
    let u = Ty::U64;
    let mut fb = FuncBuilder::export("main", &[u, u, u], u);
    let (a, b, c) = (fb.param(0), fb.param(1), fb.param(2));
    let t = fb.local(Ty::Bool);
    let [b0, app, mid, app2, end] = [(); 5].map(|_| fb.block());
    fb.assign(b0, t, bin(BinOp::Eq, copy_local(a), int(0, u)));
    fb.branch(b0, t, app, mid);
    let after = fb.call(app, Callee::Func(append), vec![copy_local(b)], None);
    fb.goto(after, mid);
    fb.assign(mid, t, bin(BinOp::Eq, copy_local(b), int(0, u)));
    fb.branch(mid, t, app2, end);
    let after = fb.call(app2, Callee::Func(append), vec![copy_local(c)], None);
    fb.goto(after, end);
    for _ in 0..pad {
        fb.assign(end, c, bin(BinOp::Add, copy_local(c), int(1, u)));
    }
    fb.ret(end, copy_local(c));
    pb.add(fb.finish());
    pb.finish()
}

#[test]
fn what_follows_appends_outside_every_loop_runs_in_a_copy() {
    let runs = [[0, 0, 7], [0, 1, 7], [1, 0, 7], [1, 1, 7]];
    let mut p = straight(3);
    let before: Vec<_> = runs.iter().map(|&a| run_main(&p, a)).collect();
    assert_eq!(before[0].1, vec![0, 7], "both append");
    assert!(appends_come_back(&p, None));
    assert!(optimize(&mut p));
    assert!(!appends_come_back(&p, None));
    for (args, before) in runs.iter().zip(before) {
        assert_eq!(run_main(&p, *args), before, "{args:?}");
    }
    assert!(!optimize(&mut straight(MAX_TAIL)), "too much follows");
}

/// `main(n)`: `xs` a local array; `a = &xs` in block `at` (0: the entry, where copy propagation
/// moves it; 1: the append's block), then `append(a, n)`.
fn local_append(at: usize) -> (Program, usize) {
    let mut pb = ProgramBuilder::new();
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)],
    );
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::Ptr, Ty::U64], Ty::Unit);
    let b = fb.block();
    fb.ret(b, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
    let append = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[Ty::U64], Ty::U64);
    let n = fb.param(0);
    let xs = fb.local(Ty::Agg(hdr));
    let a = fb.local(Ty::Ptr);
    let [b0, b1] = [(); 2].map(|_| fb.block());
    let zero = |t| Operand::Const(velt_vir::vir::Const::int(0), t);
    let empty = Rvalue::Aggregate(hdr, vec![zero(Ty::Ptr), zero(Ty::U64), zero(Ty::U64)]);
    fb.assign(b0, xs, empty);
    let addr = Rvalue::AddrOf(Place::local(xs));
    fb.assign([b0, b1][at], a, addr);
    fb.goto(b0, b1);
    let next = fb.call(
        b1,
        Callee::Func(append),
        vec![copy_local(a), copy_local(n)],
        None,
    );
    fb.ret(next, copy_local(n));
    pb.add(fb.finish());
    let p = pb.finish();
    assert_valid(&p);
    (p, b1.0 as usize)
}

#[test]
fn an_append_to_a_local_array_is_found_where_its_address_was_moved() {
    for at in [0, 1] {
        let (p, call) = local_append(at);
        let main = p.funcs.last().expect("main");
        let held = LocalAddresses::of(main);
        assert!(
            held.appended(main, call),
            "the address assigned in block {at}"
        );
    }
    // A parameter's array is not a local one.
    let (mut p, call) = local_append(1);
    let main = p.funcs.last_mut().expect("main");
    let Terminator::Call { args, .. } = &mut main.blocks[call].term else {
        panic!("the append's block calls it");
    };
    args[0] = copy_local(Local(0));
    assert!(!LocalAddresses::of(main).appended(main, call));
}

/// `main(n, m)`: a local header `h` (`p = &h`) and `for i < n { s += (*p).len; if i % m == 0 {
/// append(p) } }`, with `pad` empty blocks in the body (a loop of more than `MAX_COPY_LOOP`) and,
/// with `inner` (a type and whether it is kept), a loop `for j < m { t += j }` after them, `t` of
/// that type; kept, it goes on over the iterations and is added to the result, else it starts at
/// 0 in each and nothing reads it after that loop.
fn header_loop(pad: usize, inner: Option<(Ty, bool)>) -> (Program, usize) {
    let mut pb = ProgramBuilder::new();
    let u = Ty::U64;
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (u, 8), (u, 16)],
    );
    let len = |l: Local| Place {
        local: l,
        proj: [
            velt_vir::vir::Proj::Deref(Ty::Agg(hdr)),
            velt_vir::vir::Proj::Field(1),
        ]
        .into(),
    };
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::Ptr], Ty::Unit);
    let a = fb.param(0);
    let b = fb.block();
    let bump = bin(BinOp::Add, copy_place(len(a)), int(1, u));
    fb.push(b, velt_vir::vir::Stmt::Assign(len(a), bump));
    fb.ret(b, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
    let append = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[u, u, u], u);
    let (n, m) = (fb.param(0), fb.param(1));
    let h = fb.local(Ty::Agg(hdr));
    let p = fb.local(Ty::Ptr);
    let [i, s, l, r, j] = [(); 5].map(|_| fb.local(u));
    let t = fb.local(inner.map_or(u, |(ty, _)| ty));
    let c = fb.local(Ty::Bool);
    let [b0, head, body, app, latch, exit] = [(); 6].map(|_| fb.block());
    let zero = |t| Operand::Const(velt_vir::vir::Const::int(0), t);
    let three = Operand::Const(velt_vir::vir::Const::int(3), u);
    fb.assign(
        b0,
        h,
        Rvalue::Aggregate(hdr, vec![zero(Ty::Ptr), three, zero(u)]),
    );
    fb.assign(b0, p, Rvalue::AddrOf(Place::local(h)));
    fb.assign(b0, i, Rvalue::Use(zero(u)));
    fb.assign(b0, s, Rvalue::Use(zero(u)));
    fb.goto(b0, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    let mut at = body;
    for _ in 0..pad {
        let next = fb.block();
        fb.goto(at, next);
        at = next;
    }
    if let Some((ty, kept)) = inner {
        let [ih, ib, after] = [(); 3].map(|_| fb.block());
        let start = |fb: &mut FuncBuilder, b| fb.assign(b, t, Rvalue::Cast(zero(u), ty));
        start(&mut fb, if kept { b0 } else { at });
        fb.assign(at, j, Rvalue::Use(zero(u)));
        fb.goto(at, ih);
        fb.assign(ih, c, bin(BinOp::Lt, copy_local(j), copy_local(m)));
        fb.branch(ih, c, ib, after);
        let x = fb.local(ty);
        fb.assign(ib, x, Rvalue::Cast(copy_local(j), ty));
        fb.assign(ib, t, bin(BinOp::Add, copy_local(t), copy_local(x)));
        fb.assign(ib, j, bin(BinOp::Add, copy_local(j), int(1, u)));
        fb.goto(ib, ih);
        at = after;
    }
    fb.assign(at, l, Rvalue::Use(copy_place(len(p))));
    fb.assign(at, s, bin(BinOp::Add, copy_local(s), copy_local(l)));
    fb.assign(at, r, bin(BinOp::Rem, copy_local(i), copy_local(m)));
    fb.assign(at, c, bin(BinOp::Eq, copy_local(r), zero(u)));
    fb.branch(at, c, app, latch);
    let after = fb.call(app, Callee::Func(append), vec![copy_local(p)], None);
    fb.goto(after, latch);
    fb.assign(latch, i, bin(BinOp::Add, copy_local(i), int(1, u)));
    fb.goto(latch, head);
    if inner.is_some_and(|(_, kept)| kept) {
        let x = fb.local(u);
        fb.assign(exit, x, Rvalue::Cast(copy_local(t), u));
        fb.assign(exit, s, bin(BinOp::Add, copy_local(s), copy_local(x)));
    }
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    (pb.finish(), head.0 as usize)
}

#[test]
fn a_loop_the_reads_leave_with_its_appends_is_kept_as_a_detour() {
    // The loop writes no memory, tests only counters and reads the length of the header the
    // append is given: `invariant_reads` takes that read out and makes it again after the
    // append, so a loop of more than `MAX_COPY_LOOP` blocks is not copied; a smaller one is, and
    // one where an inner loop's float sum is live across the append. An integer sum, or a float
    // nothing reads after the inner loop, keeps the detour.
    for (pad, inner, copied) in [
        (MAX_COPY_LOOP, None, false),
        (0, None, true),
        (MAX_COPY_LOOP, Some((Ty::F64, true)), true),
        (MAX_COPY_LOOP, Some((Ty::F64, false)), false),
        (MAX_COPY_LOOP, Some((Ty::U64, true)), false),
    ] {
        let (mut p, head) = header_loop(pad, inner);
        let runs = [[0, 1, 0], [5, 1, 0], [9, 4, 0]];
        let before: Vec<_> = runs.iter().map(|&a| run_main(&p, a)).collect();
        let appends = appends(&p.funcs);
        let (aggs, externs) = (p.aggs.clone(), p.externs.clone());
        let kinds =
            crate::invariant_reads::Kinds::of(&aggs, &externs).with_appends(appends.clone());
        let main = p.funcs.len() - 1;
        assert_eq!(
            run(&appends, (&aggs, &kinds), &mut p.funcs[main]),
            copied,
            "pad {pad}, inner: {inner:?}"
        );
        assert_eq!(
            calls_in_loop(&p, head),
            usize::from(!copied),
            "pad {pad}, inner: {inner:?}"
        );
        for (args, before) in runs.iter().zip(before) {
            assert_eq!(run_main(&p, *args), before, "{args:?}");
        }
    }
    // A loop the reads leave but whose appended header is not among them (a numbered
    // argument here, not a header the loop reads): copied.
    let (mut p, head) = program(false);
    let appends = appends(&p.funcs);
    let (aggs, externs) = (p.aggs.clone(), p.externs.clone());
    let kinds = crate::invariant_reads::Kinds::of(&aggs, &externs).with_appends(appends.clone());
    let main = p.funcs.len() - 1;
    assert!(run(&appends, (&aggs, &kinds), &mut p.funcs[main]));
    assert_eq!(calls_in_loop(&p, head), 0);
}

/// `main(n, m, _)`: `for i < n { if i % m == 0 { append(i) } s = s * 3 + i }`: up to the append,
/// the iteration computes only locals it sets first, so it can start over. With `carried`,
/// `s = s * 3 + i` comes first instead: `s` is a value the loop carries, so it can't.
fn restartable_or(carried: bool) -> (Program, usize, usize) {
    let mut pb = ProgramBuilder::new();
    let append = append_fn(&mut pb);
    let u = Ty::U64;
    let mut fb = FuncBuilder::export("main", &[u, u, u], u);
    let (n, m) = (fb.param(0), fb.param(1));
    let [i, s, r] = [(); 3].map(|_| fb.local(u));
    let c = fb.local(Ty::Bool);
    let [b0, head, body, app, join, exit] = [(); 6].map(|_| fb.block());
    fb.assign(b0, i, Rvalue::Use(int(0, u)));
    fb.assign(b0, s, Rvalue::Use(int(0, u)));
    fb.goto(b0, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    if carried {
        fb.assign(body, s, bin(BinOp::Mul, copy_local(s), int(3, u)));
        fb.assign(body, s, bin(BinOp::Add, copy_local(s), copy_local(i)));
    }
    fb.assign(body, r, bin(BinOp::Rem, copy_local(i), copy_local(m)));
    fb.assign(body, c, bin(BinOp::Eq, copy_local(r), int(0, u)));
    fb.branch(body, c, app, join);
    let after = fb.call(app, Callee::Func(append), vec![copy_local(i)], None);
    fb.goto(after, join);
    if !carried {
        fb.assign(join, s, bin(BinOp::Mul, copy_local(s), int(3, u)));
        fb.assign(join, s, bin(BinOp::Add, copy_local(s), copy_local(i)));
    }
    fb.assign(join, i, bin(BinOp::Add, copy_local(i), int(1, u)));
    fb.goto(join, head);
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    (pb.finish(), head.0 as usize, app.0 as usize)
}

#[test]
fn an_append_after_a_pure_prefix_starts_its_iteration_over_in_the_copy() {
    let (mut p, head, app) = restartable_or(false);
    let before: Vec<_> = RUNS.iter().map(|&a| run_main(&p, a)).collect();
    assert!(optimize(&mut p));
    assert_eq!(calls_in_loop(&p, head), 0);
    let f = p.funcs.last().expect("main");
    let Terminator::Goto(twin) = f.blocks[app].term else {
        panic!("the append jumps to the copy");
    };
    // The twin is the copy's head: the head's statements and a branch on the same test.
    let twin = &f.blocks[twin.0 as usize];
    assert_eq!(
        format!("{:?}", twin.stmts),
        format!("{:?}", f.blocks[head].stmts)
    );
    assert!(matches!(twin.term, Terminator::Branch { .. }));
    for (args, before) in RUNS.iter().zip(before) {
        assert_eq!(run_main(&p, *args), before, "{args:?}");
    }
}

#[test]
fn of_two_appends_the_first_starts_over_and_the_second_goes_on() {
    // The second append follows the first one's call, so its iteration can't start over; that
    // must not send the first one on too, with all it has computed live across its call.
    let (mut p, head) = program(false);
    let main = p.funcs.last().expect("main");
    let appends = appends(&p.funcs);
    let sites: Vec<usize> = (0..main.blocks.len())
        .filter(|&b| calls_append(&appends, &main.blocks[b].term))
        .collect();
    let before: Vec<_> = RUNS.iter().map(|&a| run_main(&p, a)).collect();
    assert!(optimize(&mut p));
    let f = p.funcs.last().expect("main");
    let twin = |b: usize| match f.blocks[b].term {
        Terminator::Goto(t) => &f.blocks[t.0 as usize],
        _ => panic!("the append jumps to the copy"),
    };
    let [first, second] = sites[..] else {
        panic!("two appends");
    };
    assert_eq!(
        format!("{:?}", twin(first).stmts),
        format!("{:?}", f.blocks[head].stmts)
    );
    assert!(matches!(twin(first).term, Terminator::Branch { .. }));
    assert!(matches!(twin(second).term, Terminator::Call { .. }));
    for (args, before) in RUNS.iter().zip(before) {
        assert_eq!(run_main(&p, *args), before, "{args:?}");
    }
}

#[test]
fn an_append_after_a_carried_value_is_set_goes_on_from_the_append() {
    // `s` is set before the append and read at the head: starting the iteration over would set
    // it twice, so the append goes on in the rest of its iteration instead.
    let (mut p, head, app) = restartable_or(true);
    let before: Vec<_> = RUNS.iter().map(|&a| run_main(&p, a)).collect();
    assert!(optimize(&mut p));
    let f = p.funcs.last().expect("main");
    let Terminator::Goto(twin) = f.blocks[app].term else {
        panic!("the append jumps to the copy");
    };
    let twin = &f.blocks[twin.0 as usize];
    assert!(
        matches!(twin.term, Terminator::Call { .. }),
        "the append's twin, not the head"
    );
    assert_ne!(
        format!("{:?}", twin.stmts),
        format!("{:?}", f.blocks[head].stmts)
    );
    for (args, before) in RUNS.iter().zip(before) {
        assert_eq!(run_main(&p, *args), before, "{args:?}");
    }
}

/// `main` returns by way of a loop with two ways in, left at once.
fn with_two_entries(p: &mut Program) {
    use velt_vir::vir::{BasicBlock, BlockId, Const};
    let f = p.funcs.last_mut().expect("main");
    let n = f.blocks.len() as u32;
    let yes = || Operand::Const(Const::Bool(true), Ty::Bool);
    let branch = |then, els| Terminator::Branch {
        cond: yes(),
        then: BlockId(then),
        els: BlockId(els),
    };
    let ret = (f.blocks.iter_mut())
        .find(|b| matches!(b.term, Terminator::Return(_)))
        .expect("main returns");
    let ret = std::mem::replace(&mut ret.term, branch(n, n + 1));
    for term in [Terminator::Goto(BlockId(n + 1)), branch(n + 2, n), ret] {
        f.blocks.push(BasicBlock {
            stmts: vec![],
            term,
        });
        if !f.locs.is_empty() {
            f.locs.push(vec![None]);
        }
    }
}

#[test]
fn a_loop_with_two_ways_in_elsewhere_changes_nothing_for_the_others() {
    let (mut p, head) = program(false);
    with_two_entries(&mut p);
    let before: Vec<_> = RUNS.iter().map(|&r| run_main(&p, r)).collect();
    assert!(optimize(&mut p), "the loop around the append is copied");
    let f = p.funcs.last().expect("main");
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let (loops, all) = clean_loops(f, &preds, &doms);
    assert!(!all, "the other loop has two ways in");
    let lp = (loops.iter().find(|l| l.head == head)).expect("the loop is still one");
    let calls = |b: usize| matches!(f.blocks[b].term, Terminator::Call { .. });
    assert!(!(0..f.blocks.len()).any(|b| lp.body[b] && calls(b)));
    let after: Vec<_> = RUNS.iter().map(|&r| run_main(&p, r)).collect();
    assert_eq!(before, after);
}
