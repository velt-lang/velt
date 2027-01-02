//! Unit tests for taking reads out of loops with appends at an array's length in them (#4110),
//! on hand-built VIR.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, Callee, Const, Program};

/// `main(n, m)`: a local array header `h` (`p = &h`), and a loop `for i < n { s += (*p).len; if
/// i % m == 0 { append(p) } }`, where the append adds one to the length (#4110), with `pad`
/// empty blocks in the body. Returns the program.
fn appending_loop(pad: usize) -> Program {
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
        proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(1)].into(),
    };
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::Ptr], Ty::Unit);
    let a = fb.param(0);
    let b = fb.block();
    let bump = bin(BinOp::Add, copy_place(len(a)), int(1, u));
    fb.push(b, Stmt::Assign(len(a), bump));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let append = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[u, u], u);
    let (n, m) = (fb.param(0), fb.param(1));
    let h = fb.local(Ty::Agg(hdr));
    let p = fb.local(Ty::Ptr);
    let [i, s, l, r] = [(); 4].map(|_| fb.local(u));
    let c = fb.local(Ty::Bool);
    let [b0, head, body, app, latch, exit] = [(); 6].map(|_| fb.block());
    let zero = |t| Operand::Const(Const::int(0), t);
    let three = Operand::Const(Const::int(3), u);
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
    fb.assign(at, l, Rvalue::Use(copy_place(len(p))));
    fb.assign(at, s, bin(BinOp::Add, copy_local(s), copy_local(l)));
    fb.assign(at, r, bin(BinOp::Rem, copy_local(i), copy_local(m)));
    fb.assign(at, c, bin(BinOp::Eq, copy_local(r), zero(u)));
    fb.branch(at, c, app, latch);
    let after = fb.call(app, Callee::Func(append), vec![copy_local(p)], None);
    fb.goto(after, latch);
    fb.assign(latch, i, bin(BinOp::Add, copy_local(i), int(1, u)));
    fb.goto(latch, head);
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    pb.finish()
}

#[test]
fn an_append_lets_the_reads_out_and_they_are_made_again_after_it() {
    // A loop of copy size (`append_versions::MAX_COPY_LOOP` blocks or fewer) is copied there,
    // so its reads stay: the copy's loop keeps plain reads.
    let mut small = appending_loop(0);
    let (aggs, externs) = (small.aggs.clone(), small.externs.clone());
    let appends: Vec<bool> = small.funcs.iter().map(crate::inline::is_append).collect();
    let kinds = Kinds::of(&aggs, &externs).with_appends(appends);
    assert!(!run(&aggs, &kinds, &mut small.funcs[1]));
    let before = appending_loop(crate::append_versions::MAX_COPY_LOOP);
    let appends: Vec<bool> = before.funcs.iter().map(crate::inline::is_append).collect();
    let run_it = |p: &Program, n: u64, m: u64| {
        Interp::new(p, RecordingHost::default()).call_symbol("main", &[n, m])
    };
    // Without the appends known, the call keeps the read in the loop.
    let mut plain = before.clone();
    let (aggs, externs) = (plain.aggs.clone(), plain.externs.clone());
    assert!(!run(
        &aggs,
        &Kinds::of(&aggs, &externs),
        &mut plain.funcs[1]
    ));
    let mut after = before.clone();
    let kinds = Kinds::of(&aggs, &externs).with_appends(appends);
    assert!(run(&aggs, &kinds, &mut after.funcs[1]));
    assert_valid(&after);
    let f = &after.funcs[1];
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let loops = natural_loops(f, &preds, &doms).expect("reducible");
    // The read in the loop is now only the one made again after the call.
    let in_loop = |b: usize| loops.iter().any(|lp| lp.body[b]);
    let reads = (f.blocks.iter().enumerate())
        .filter(|(b, block)| in_loop(*b) && block.stmts.iter().any(derefs_in))
        .count();
    assert_eq!(reads, 1, "{f:?}");
    // 3 + 4 + 4 + 5 + 5 + ... : every read sees the appends before it.
    assert_eq!(run_it(&before, 6, 2), Ok(3 + 4 + 4 + 5 + 5 + 6));
    for (n, m) in [(0, 1), (1, 1), (6, 2), (9, 1), (10, 3), (5, 100)] {
        assert_eq!(
            run_it(&after, n, m),
            run_it(&before, n, m),
            "n = {n}, m = {m}"
        );
    }
}

/// Whether statement `s` reads through a pointer.
fn derefs_in(s: &Stmt) -> bool {
    let mut found = false;
    stmt_operands(s, &mut |op| {
        found |=
            matches!(op, Operand::Copy(p) if p.proj.iter().any(|x| matches!(x, Proj::Deref(_))));
    });
    found
}

/// `main(n, m)`: an object `o` (`Holder object { n, xs: T[] }`, `po = &o`) and a loop of more
/// than `append_versions::MAX_COPY_LOOP` blocks `for i < n { s += o.xs.length; if i % m == 0 {
/// append(&o.xs) } }`, the address of the field made in the loop (`q = &(*po).1`).
fn field_appending_loop() -> Program {
    let mut pb = ProgramBuilder::new();
    let u = Ty::U64;
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (u, 8), (u, 16)],
    );
    let obj = pb.agg("Holder object", 32, 8, &[(u, 0), (Ty::Agg(hdr), 8)]);
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::Ptr], Ty::Unit);
    let a = fb.param(0);
    let b = fb.block();
    let alen = Place {
        local: a,
        proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(1)].into(),
    };
    let bump = bin(BinOp::Add, copy_place(alen.clone()), int(1, u));
    fb.push(b, Stmt::Assign(alen, bump));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let append = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[u, u], u);
    let (n, m) = (fb.param(0), fb.param(1));
    let o = fb.local(Ty::Agg(obj));
    let po = fb.local(Ty::Ptr);
    let q = fb.local(Ty::Ptr);
    let [i, s, l, r] = [(); 4].map(|_| fb.local(u));
    let c = fb.local(Ty::Bool);
    let [b0, head, body, app, latch, exit] = [(); 6].map(|_| fb.block());
    let zero = |t| Operand::Const(Const::int(0), t);
    let three = Operand::Const(Const::int(3), u);
    let xs = Rvalue::Aggregate(hdr, vec![zero(Ty::Ptr), three, zero(u)]);
    let h = fb.local(Ty::Agg(hdr));
    fb.assign(b0, h, xs);
    fb.assign(b0, o, Rvalue::Aggregate(obj, vec![zero(u), copy_local(h)]));
    fb.assign(b0, po, Rvalue::AddrOf(Place::local(o)));
    fb.assign(b0, i, Rvalue::Use(zero(u)));
    fb.assign(b0, s, Rvalue::Use(zero(u)));
    fb.goto(b0, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    let mut at = body;
    for _ in 0..crate::append_versions::MAX_COPY_LOOP {
        let next = fb.block();
        fb.goto(at, next);
        at = next;
    }
    let field = |f: u32| Place {
        local: po,
        proj: [Proj::Deref(Ty::Agg(obj)), Proj::Field(1), Proj::Field(f)].into(),
    };
    fb.assign(at, l, Rvalue::Use(copy_place(field(1))));
    fb.assign(at, s, bin(BinOp::Add, copy_local(s), copy_local(l)));
    fb.assign(at, r, bin(BinOp::Rem, copy_local(i), copy_local(m)));
    fb.assign(at, c, bin(BinOp::Eq, copy_local(r), zero(u)));
    fb.branch(at, c, app, latch);
    let xs_place = Place {
        local: po,
        proj: [Proj::Deref(Ty::Agg(obj)), Proj::Field(1)].into(),
    };
    fb.assign(app, q, Rvalue::AddrOf(xs_place));
    let after = fb.call(app, Callee::Func(append), vec![copy_local(q)], None);
    fb.goto(after, latch);
    fb.assign(latch, i, bin(BinOp::Add, copy_local(i), int(1, u)));
    fb.goto(latch, head);
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    pb.finish()
}

#[test]
fn an_append_given_an_address_the_loop_makes_takes_nothing_out() {
    // `&o.xs` made in the loop: the length the loop reads is `o.xs.length` through the object,
    // not through the append's argument, so the loop is no detour (`append_versions` copies
    // it) and its reads stay, as they would after any call (#4122, `matmul_index`'s `c.data`).
    let mut p = field_appending_loop();
    let appends: Vec<bool> = p.funcs.iter().map(crate::inline::is_append).collect();
    let (aggs, externs) = (p.aggs.clone(), p.externs.clone());
    let kinds = Kinds::of(&aggs, &externs).with_appends(appends);
    let f = &p.funcs[1];
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let loops = natural_loops(f, &preds, &doms).expect("reducible");
    assert_eq!(
        keeps_appends(&aggs, &kinds, f, (&loops, &doms)),
        vec![false]
    );
    assert!(!run(&aggs, &kinds, &mut p.funcs[1]));
}

/// `main(n, m)`: a local array header `h` (`p = &h`) and `for k < n { for i < m { s += (*p).len;
/// if i % 2 == 0 { append(p) } (padding) } s += (*p).len }`: the outer loop reads the length the
/// inner loop's appends change. The inner loop is larger than `append_versions::MAX_COPY_LOOP`.
fn nested_appending_loop() -> Program {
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
        proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(1)].into(),
    };
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::Ptr], Ty::Unit);
    let a = fb.param(0);
    let b = fb.block();
    let bump = bin(BinOp::Add, copy_place(len(a)), int(1, u));
    fb.push(b, Stmt::Assign(len(a), bump));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let append = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[u, u], u);
    let (n, m) = (fb.param(0), fb.param(1));
    let h = fb.local(Ty::Agg(hdr));
    let p = fb.local(Ty::Ptr);
    let [k, i, s, l, r] = [(); 5].map(|_| fb.local(u));
    let c = fb.local(Ty::Bool);
    let [b0, oh, ob, ih, ib, app, il, ol, exit] = [(); 9].map(|_| fb.block());
    let zero = |t| Operand::Const(Const::int(0), t);
    let three = Operand::Const(Const::int(3), u);
    fb.assign(
        b0,
        h,
        Rvalue::Aggregate(hdr, vec![zero(Ty::Ptr), three, zero(u)]),
    );
    fb.assign(b0, p, Rvalue::AddrOf(Place::local(h)));
    fb.assign(b0, k, Rvalue::Use(zero(u)));
    fb.assign(b0, s, Rvalue::Use(zero(u)));
    fb.goto(b0, oh);
    // The outer loop.
    fb.assign(oh, c, bin(BinOp::Lt, copy_local(k), copy_local(n)));
    fb.branch(oh, c, ob, exit);
    fb.assign(ob, i, Rvalue::Use(zero(u)));
    fb.goto(ob, ih);
    // The inner loop, padded past a copy loop's size.
    fb.assign(ih, c, bin(BinOp::Lt, copy_local(i), copy_local(m)));
    fb.branch(ih, c, ib, ol);
    let mut at = ib;
    for _ in 0..crate::append_versions::MAX_COPY_LOOP {
        let next = fb.block();
        fb.goto(at, next);
        at = next;
    }
    // As a bounds check would, the inner loop reads the length too.
    fb.assign(at, l, Rvalue::Use(copy_place(len(p))));
    fb.assign(at, s, bin(BinOp::Add, copy_local(s), copy_local(l)));
    fb.assign(at, r, bin(BinOp::Rem, copy_local(i), int(2, u)));
    fb.assign(at, c, bin(BinOp::Eq, copy_local(r), zero(u)));
    fb.branch(at, c, app, il);
    let after = fb.call(app, Callee::Func(append), vec![copy_local(p)], None);
    fb.goto(after, il);
    fb.assign(il, i, bin(BinOp::Add, copy_local(i), int(1, u)));
    fb.goto(il, ih);
    // After the inner loop: the outer loop reads the length.
    fb.assign(ol, l, Rvalue::Use(copy_place(len(p))));
    fb.assign(ol, s, bin(BinOp::Add, copy_local(s), copy_local(l)));
    fb.assign(ol, k, bin(BinOp::Add, copy_local(k), int(1, u)));
    fb.goto(ol, oh);
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    pb.finish()
}

#[test]
fn an_outer_loop_reads_again_what_an_inner_loop_appends() {
    // The outer loop's length read leaves it; the inner loop's appends make it again, so each
    // run of the outer loop sees the length the appends left.
    let before = nested_appending_loop();
    let appends: Vec<bool> = before.funcs.iter().map(crate::inline::is_append).collect();
    let run_it = |p: &Program, n: u64, m: u64| {
        Interp::new(p, RecordingHost::default()).call_symbol("main", &[n, m])
    };
    let mut after = before.clone();
    let (aggs, externs) = (after.aggs.clone(), after.externs.clone());
    let kinds = Kinds::of(&aggs, &externs).with_appends(appends);
    assert!(run(&aggs, &kinds, &mut after.funcs[1]));
    assert_valid(&after);
    // n = 1, m = 3: reads 3, append, 4, 4, append, then 5 after the inner loop.
    assert_eq!(run_it(&before, 1, 3), Ok(3 + 4 + 4 + 5));
    for (n, m) in [(0, 1), (1, 0), (2, 4), (3, 5), (5, 1), (4, 9)] {
        assert_eq!(
            run_it(&after, n, m),
            run_it(&before, n, m),
            "n = {n}, m = {m}"
        );
    }
    // No read of the length is left in the outer loop's own blocks: it is in front of the loop
    // and after the append.
    let f = &after.funcs[1];
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let loops = natural_loops(f, &preds, &doms).expect("reducible");
    let outer = loops.iter().max_by_key(|lp| lp.size).expect("two loops");
    let inner = loops.iter().min_by_key(|lp| lp.size).expect("two loops");
    let reads_len = |b: &velt_vir::vir::BasicBlock| b.stmts.iter().any(derefs_in);
    let outer_only = (0..f.blocks.len()).filter(|&b| outer.body[b] && !inner.body[b]);
    let after_append = |b: usize| {
        (f.blocks.iter())
            .any(|x| matches!(&x.term, Terminator::Call { next, .. } if next.0 as usize == b))
    };
    for b in outer_only {
        assert!(
            !reads_len(&f.blocks[b]) || after_append(b),
            "bb{b} reads the length in the loop"
        );
    }
}
