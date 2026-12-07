//! Unit tests for `dropped_zeros` on hand-built VIR: the liveness's chunks, loops and work
//! (`dropped_zeros_live.rs`), and the shapes the reviews of #4235 found.

use super::tests::{no_runtime, run_pass, zeros, After};
use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, BlockId, Callee, Const, Linkage, Place, Program, Proj, Stmt};

/// `g()`: `n` strings, each made, read, dropped (zeroed) on the path that owns nothing and
/// handed to the runtime's drop on the other, as lowering writes `const s = \`${v}\``. `scoped`:
/// each dropped before the next is made (a block-scoped string); else all made first and dropped
/// at the end (one scope). (#4235's review: a walk to the end from each drop was quadratic, and
/// so was a pass over every block for each chunk.)
fn many_strings(n: usize, scoped: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    let drop = pb.ext("velt_hook_str_drop", &[Ty::Ptr], Ty::Unit, false);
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
        // Seeds, visits and decisions (with their statements) and set words, all chunks: about
        // the function's size, whatever the number of chunks (a pass over every block per chunk
        // would be about 80 times it).
        let size = size_of(g);
        assert!(
            work <= 2 * size,
            "scoped {scoped}: work {work} for {size} blocks and statements"
        );
    }
}

#[test]
fn a_loop_settles_in_a_few_sweeps() {
    let (p, ..) = run_pass(After::LoopReadsFirst);
    let f = p.funcs.iter().find(|f| f.symbol == "f").unwrap();
    let (dead, work) = dead_stores(&Runtime::find(&p), f);
    assert!(dead.is_empty());
    assert!(work <= 8 * size_of(f), "{work}");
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
    // The seeds (the entry and the last block, 2); the last block visited (1 + its statement)
    // and given a set (1); the entry (1 + its 4 statements: nothing live, no set); the 1,999
    // blocks between, each visited (1) and given a set (1); the entry again (5); its decision
    // (5).
    assert_eq!(work, 2 + 2 + 1 + 5 + 1999 * 2 + 5 + 5);
}

/// The blocks and statements of `f`, the unit of the liveness's work.
fn size_of(f: &Function) -> usize {
    f.blocks.len() + f.blocks.iter().map(|b| b.stmts.len()).sum::<usize>()
}

/// `l.0 = l.1 = l.2 = 0` in block `b`: a drop of a string that owns nothing.
fn push_zeros(f: &mut FuncBuilder, b: BlockId, l: Local) {
    for k in 0..3 {
        let zero = Rvalue::Use(Operand::Const(Const::Int(0), Ty::U64));
        f.push(b, Stmt::Assign(field(l, k), zero));
    }
}

/// `{v, v + 1, v + 2}`.
fn string_of(v: i128) -> Rvalue {
    Rvalue::Aggregate(
        STR_AGG,
        vec![int(v, Ty::U64), int(v + 1, Ty::U64), int(v + 2, Ty::U64)],
    )
}

/// Runs the pass on `f()` (built into a program with `env`), checks the result is the same,
/// and returns how many zero stores went.
fn removed_keeping_the_result(build: impl FnOnce(&mut ProgramBuilder) -> Function) -> usize {
    let mut pb = ProgramBuilder::new();
    let f = build(&mut pb);
    pb.add(f);
    let p = pb.finish();
    assert_valid(&p);
    let mut q = p.clone();
    let i = q.funcs.iter().position(|f| f.symbol == "f").unwrap();
    let rt = Runtime::find(&q);
    let before = zeros(&q);
    run(&rt, &mut q.funcs[i]);
    assert_valid(&q);
    let res = |p: &Program| {
        Interp::new(p, RecordingHost::default())
            .call_symbol("f", &[])
            .expect("f runs")
    };
    assert_eq!(res(&q), res(&p), "the zeros changed the result");
    before - zeros(&q)
}

#[test]
fn a_rejected_candidate_leaves_no_pointer_unseen() {
    // `a`'s address escapes through `p`, which later points to `b`: `b` keeps its zeros too
    // (a walk that reused the rejected one's marks skipped `p`).
    let removed = removed_keeping_the_result(|pb| {
        let env = pb.agg("env", 8, 8, &[(Ty::Ptr, 0)]);
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        let (a, b) = (f.local(Ty::Agg(STR_AGG)), f.local(Ty::Agg(STR_AGG)));
        let (p, e, w) = (f.local(Ty::Ptr), f.local(Ty::Agg(env)), f.local(Ty::U64));
        let bb = f.block();
        f.assign(bb, a, string_of(1));
        f.assign(bb, b, string_of(7));
        f.assign(bb, p, Rvalue::AddrOf(Place::local(a)));
        f.assign(bb, e, Rvalue::Aggregate(env, vec![copy_local(p)]));
        push_zeros(&mut f, bb, a);
        f.assign(bb, p, Rvalue::AddrOf(Place::local(b)));
        push_zeros(&mut f, bb, b);
        let mut word = deref(p, Ty::Agg(STR_AGG));
        word.proj.push(Proj::Field(1));
        f.assign(bb, w, Rvalue::Use(copy_place(word)));
        f.ret(bb, copy_local(w));
        f.finish()
    });
    assert_eq!(removed, 0);
}

#[test]
fn a_read_in_the_next_iteration_keeps_the_zeros() {
    // The header reads `s.1`; the body makes `s`, the next block zeroes it, the latch jumps
    // back. The back edge leaves from a block numbered above the zero store's: the floor must
    // come down to the header through it.
    let removed = removed_keeping_the_result(|_| {
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        let s = f.local(Ty::Agg(STR_AGG));
        let (out, i, w, c) = (
            f.local(Ty::U64),
            f.local(Ty::I64),
            f.local(Ty::U64),
            f.local(Ty::Bool),
        );
        let (entry, head, body, zb, latch, exit) = (
            f.block(),
            f.block(),
            f.block(),
            f.block(),
            f.block(),
            f.block(),
        );
        f.assign(entry, out, Rvalue::Use(int(0, Ty::U64)));
        f.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
        f.assign(entry, s, string_of(1));
        f.goto(entry, head);
        f.assign(head, w, Rvalue::Use(copy_place(field(s, 1))));
        f.assign(head, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
        f.assign(head, c, bin(BinOp::Lt, copy_local(i), int(3, Ty::I64)));
        f.branch(head, c, body, exit);
        f.assign(body, s, string_of(10));
        f.goto(body, zb);
        push_zeros(&mut f, zb, s);
        f.assign(zb, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
        f.goto(zb, latch);
        f.goto(latch, head);
        f.ret(exit, copy_local(out));
        f.finish()
    });
    assert_eq!(removed, 0);
}

#[test]
fn a_read_in_the_outer_loop_keeps_the_inner_loops_zeros() {
    // The inner loop zeroes `s`; the outer loop's next iteration reads `s.1`. The inner header
    // exits to the outer latch, which reverse postorder numbers below the zero store: the floor
    // comes down through the inner back edge first, then through the outer one (a fixed point,
    // not one step).
    let removed = removed_keeping_the_result(|_| {
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        let s = f.local(Ty::Agg(STR_AGG));
        let (out, i, j, w) = (
            f.local(Ty::U64),
            f.local(Ty::I64),
            f.local(Ty::I64),
            f.local(Ty::U64),
        );
        let (c, c2) = (f.local(Ty::Bool), f.local(Ty::Bool));
        let (entry, h0, a, h1, z, l1, l0, exit) = (
            f.block(),
            f.block(),
            f.block(),
            f.block(),
            f.block(),
            f.block(),
            f.block(),
            f.block(),
        );
        f.assign(entry, out, Rvalue::Use(int(0, Ty::U64)));
        f.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
        f.assign(entry, s, string_of(5));
        f.goto(entry, h0);
        f.assign(h0, c, bin(BinOp::Lt, copy_local(i), int(3, Ty::I64)));
        f.branch(h0, c, a, exit);
        f.assign(a, w, Rvalue::Use(copy_place(field(s, 1))));
        f.assign(a, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
        f.assign(a, j, Rvalue::Use(int(0, Ty::I64)));
        f.goto(a, h1);
        f.assign(h1, c2, bin(BinOp::Lt, copy_local(j), int(2, Ty::I64)));
        f.branch(h1, c2, z, l0);
        push_zeros(&mut f, z, s);
        f.goto(z, l1);
        f.assign(l1, j, bin(BinOp::Add, copy_local(j), int(1, Ty::I64)));
        f.goto(l1, h1);
        f.assign(l0, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
        f.goto(l0, h0);
        f.ret(exit, copy_local(out));
        f.finish()
    });
    assert_eq!(removed, 0);
}

#[test]
fn a_block_that_names_only_a_pointer_is_seeded() {
    // `p = &s`, `s` zeroed, then a block of its own reads `(*p).1`.
    let removed = removed_keeping_the_result(|_| {
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        let s = f.local(Ty::Agg(STR_AGG));
        let (p, w) = (f.local(Ty::Ptr), f.local(Ty::U64));
        let (b0, b1) = (f.block(), f.block());
        f.assign(b0, s, string_of(1));
        f.assign(b0, p, Rvalue::AddrOf(Place::local(s)));
        push_zeros(&mut f, b0, s);
        f.goto(b0, b1);
        let mut word = deref(p, Ty::Agg(STR_AGG));
        word.proj.push(Proj::Field(1));
        f.assign(b1, w, Rvalue::Use(copy_place(word)));
        f.ret(b1, copy_local(w));
        f.finish()
    });
    assert_eq!(removed, 0);
}

#[test]
fn chunks_share_no_state() {
    // 130 strings, three chunks. `s0`..`s63` are zeroed first, then assigned whole before any
    // read: those zeros go. Each later `s(k)` is zeroed, then read beside an assignment of
    // `s(k - 64)`, the candidate with its index in the chunk before: those zeros stay.
    let removed = removed_keeping_the_result(|_| {
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        let out = f.local(Ty::U64);
        let ss: Vec<Local> = (0..130).map(|_| f.local(Ty::Agg(STR_AGG))).collect();
        let (w1, w2) = (f.local(Ty::U64), f.local(Ty::U64));
        let mut b = f.block();
        f.assign(b, out, Rvalue::Use(int(0, Ty::U64)));
        for (k, &s) in ss.iter().enumerate() {
            f.assign(b, s, string_of(10 * k as i128));
        }
        for &s in &ss[..64] {
            push_zeros(&mut f, b, s);
        }
        for k in 64..130 {
            let (zb, rb) = (f.block(), f.block());
            f.goto(b, zb);
            push_zeros(&mut f, zb, ss[k]);
            f.goto(zb, rb);
            f.assign(rb, ss[k - 64], string_of(5));
            f.assign(rb, w1, Rvalue::Use(copy_place(field(ss[k], 1))));
            f.assign(rb, w2, Rvalue::Use(copy_place(field(ss[k - 64], 0))));
            f.assign(rb, out, bin(BinOp::Add, copy_local(out), copy_local(w1)));
            f.assign(rb, out, bin(BinOp::Add, copy_local(out), copy_local(w2)));
            b = rb;
        }
        f.ret(b, copy_local(out));
        f.finish()
    });
    assert_eq!(removed, 3 * 64);
}

#[test]
fn candidates_out_of_floor_order_keep_their_zeros() {
    // 70 strings zeroed in the reverse of their order, one block each, and all read at the
    // end: every zero stays. Their floors descend as their locals ascend.
    let removed = removed_keeping_the_result(|_| {
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        let out = f.local(Ty::U64);
        let ss: Vec<Local> = (0..70).map(|_| f.local(Ty::Agg(STR_AGG))).collect();
        let w = f.local(Ty::U64);
        let mut b = f.block();
        f.assign(b, out, Rvalue::Use(int(0, Ty::U64)));
        for (k, &s) in ss.iter().enumerate() {
            f.assign(b, s, string_of(10 * k as i128));
        }
        for &s in ss.iter().rev() {
            let zb = f.block();
            f.goto(b, zb);
            push_zeros(&mut f, zb, s);
            b = zb;
        }
        let end = f.block();
        f.goto(b, end);
        for &s in &ss {
            f.assign(end, w, Rvalue::Use(copy_place(field(s, 1))));
            f.assign(end, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
        }
        f.ret(end, copy_local(out));
        f.finish()
    });
    assert_eq!(removed, 0);
}

/// `f()`: a loop whose body makes `n` strings, reads them all, then zeroes them, one block
/// each: every string lives across the body, so every chunk's floor is the loop's header.
fn loop_body_strings(f: &mut FuncBuilder, n: usize) {
    let (out, i, w, c) = (
        f.local(Ty::U64),
        f.local(Ty::I64),
        f.local(Ty::U64),
        f.local(Ty::Bool),
    );
    let ss: Vec<Local> = (0..n).map(|_| f.local(Ty::Agg(STR_AGG))).collect();
    let (entry, head, exit) = (f.block(), f.block(), f.block());
    f.assign(entry, out, Rvalue::Use(int(0, Ty::U64)));
    f.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
    f.goto(entry, head);
    f.assign(head, c, bin(BinOp::Lt, copy_local(i), int(2, Ty::I64)));
    let mut b = f.block();
    f.branch(head, c, b, exit);
    for (k, &s) in ss.iter().enumerate() {
        f.assign(b, s, string_of(k as i128));
        let next = f.block();
        f.goto(b, next);
        b = next;
    }
    for &s in &ss {
        f.assign(b, w, Rvalue::Use(copy_place(field(s, 1))));
        f.assign(b, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
    }
    for &s in &ss {
        let next = f.block();
        f.goto(b, next);
        push_zeros(f, next, s);
        b = next;
    }
    f.assign(b, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    f.goto(b, head);
    f.ret(exit, copy_local(out));
}

#[test]
fn strings_across_a_loop_body_stop_at_the_budget() {
    // Each chunk would walk the whole body: the budget stops the pass, and the strings left
    // keep their zeros.
    let n = 12000;
    let mut pb = ProgramBuilder::new();
    let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
    loop_body_strings(&mut f, n);
    pb.add(f.finish());
    let p = pb.finish();
    let g = &p.funcs[0];
    let (dead, work) = dead_stores(&Runtime::find(&p), g);
    let size = size_of(g);
    assert!(work <= BUDGET * size, "work {work} for size {size}");
    // Some chunks were decided before the budget ran out, and not all.
    assert!(
        !dead.is_empty() && dead.len() < 3 * n,
        "{} of {}",
        dead.len(),
        3 * n
    );
}

#[test]
fn strings_across_a_loop_body_keep_their_result() {
    let removed = removed_keeping_the_result(|_| {
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        loop_body_strings(&mut f, 150);
        f.finish()
    });
    // The next iteration assigns each string before reading it: all its zeros go.
    assert_eq!(removed, 3 * 150);
}

#[test]
fn one_pointer_shared_by_many_strings_rejects_them() {
    // `p = &s(k)` for every string, one pointer local: its candidates keep their zeros, and
    // nothing walks a list per string for each block that names `p`.
    let n = 4000;
    let mut pb = ProgramBuilder::new();
    let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
    let (p, out, w) = (f.local(Ty::Ptr), f.local(Ty::U64), f.local(Ty::U64));
    let mut b = f.block();
    f.assign(b, out, Rvalue::Use(int(0, Ty::U64)));
    for k in 0..n {
        let s = f.local(Ty::Agg(STR_AGG));
        let next = f.block();
        f.goto(b, next);
        b = next;
        f.assign(b, s, string_of(k as i128));
        f.assign(b, p, Rvalue::AddrOf(Place::local(s)));
        let mut word = deref(p, Ty::Agg(STR_AGG));
        word.proj.push(Proj::Field(1));
        f.assign(b, w, Rvalue::Use(copy_place(word)));
        f.assign(b, out, bin(BinOp::Add, copy_local(out), copy_local(w)));
        push_zeros(&mut f, b, s);
    }
    f.ret(b, copy_local(out));
    pb.add(f.finish());
    let prog = pb.finish();
    let (dead, work) = dead_stores(&Runtime::find(&prog), &prog.funcs[0]);
    assert!(dead.is_empty());
    assert_eq!(work, 0);
}

#[test]
fn a_statement_naming_two_chunks_reads_only_its_own() {
    // 66 strings, two chunks: `s0`..`s63`, then `s65` and `s64` (in floor order). `s1 = s65`
    // names a candidate of each chunk, so both step through it; `s64`'s zeros, which a later
    // read sees, stay.
    let removed = removed_keeping_the_result(|_| {
        let mut f = FuncBuilder::new("f", &[], Ty::U64, Linkage::Export);
        let ss: Vec<Local> = (0..66).map(|_| f.local(Ty::Agg(STR_AGG))).collect();
        let w = f.local(Ty::U64);
        let (entry, z, r) = (f.block(), f.block(), f.block());
        for (k, &s) in ss.iter().enumerate() {
            f.assign(entry, s, string_of(10 * k as i128));
        }
        for &s in ss[..64].iter().chain([&ss[65]]) {
            push_zeros(&mut f, entry, s);
        }
        f.goto(entry, z);
        push_zeros(&mut f, z, ss[64]);
        f.goto(z, r);
        f.assign(r, ss[1], Rvalue::Use(copy_local(ss[65])));
        f.assign(r, w, Rvalue::Use(copy_place(field(ss[64], 1))));
        f.ret(r, copy_local(w));
        f.finish()
    });
    assert_eq!(removed, 3 * 64);
}
