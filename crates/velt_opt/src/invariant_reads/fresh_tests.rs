//! Unit tests for the reads made again after an append to an array the function allocated and
//! keeps to itself (`fresh`), on hand-built VIR.

use super::*;
use crate::interp::{Interp, Memory, Trap};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, Callee, Const, ExternFn, Program};

/// How the appended array's pointer is made or used, besides the loop.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// `a = velt_heap_alloc(24, 8)`, used only in the loop and freed after it.
    Fresh,
    /// `Fresh`, with `a` stored into the other header's data field before the loop.
    Stored,
    /// `Fresh`, with `a` passed to an opaque `keep(a)` before the loop.
    Kept,
    /// `a` is the other header itself (`a = other`): the append changes what both reads read.
    Same,
}

/// A heap for the interpreter: `velt_heap_alloc` allocates, `other()` returns a header of
/// length 5 it allocates, `keep` and `velt_heap_free` do nothing.
#[derive(Default)]
struct Heap;

impl crate::interp::Host for Heap {
    fn call(&mut self, ext: &ExternFn, args: &[u64], mem: &mut Memory) -> Result<u64, Trap> {
        match ext.symbol.as_str() {
            "velt_heap_alloc" => mem.alloc_heap(args[0], args[1]),
            "other" => {
                let p = mem.alloc_heap(24, 8)?;
                let mut bytes = vec![0u8; 24];
                bytes[8] = 5;
                mem.write(p, &bytes)?;
                Ok(p)
            }
            _ => Ok(0),
        }
    }
}

/// `main(n, m)`: `o = other()` (a header of length 5) and `a`, an array header made as `shape`
/// says; a loop of more than `append_versions::MAX_COPY_LOOP` blocks `for i < n { s += o.len +
/// a.len; if i % m == 0 { append(a) } }`; returns `s`. Also the function's index.
fn program(shape: Shape) -> (Program, usize) {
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
    let alloc = pb.ext("velt_heap_alloc", &[u, u], Ty::Ptr, false);
    let free = pb.ext("velt_heap_free", &[Ty::Ptr, u, u], Ty::Unit, false);
    let other = pb.ext("other", &[], Ty::Ptr, false);
    let keep = pb.ext("keep", &[Ty::Ptr], Ty::Unit, false);
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::Ptr], Ty::Unit);
    let p = fb.param(0);
    let b = fb.block();
    let bump = bin(BinOp::Add, copy_place(len(p)), int(1, u));
    fb.push(b, Stmt::Assign(len(p), bump));
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let append = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("main", &[u, u], u);
    let (n, m) = (fb.param(0), fb.param(1));
    let (o, a) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    let [i, s, l, r] = [(); 4].map(|_| fb.local(u));
    let c = fb.local(Ty::Bool);
    let zero = |t| Operand::Const(Const::int(0), t);
    let b0 = fb.block();
    let b1 = fb.call(b0, Callee::Extern(other), vec![], Some(o));
    let b2 = if shape == Shape::Same {
        fb.assign(b1, a, Rvalue::Use(copy_local(o)));
        b1
    } else {
        let b2 = fb.call(
            b1,
            Callee::Extern(alloc),
            vec![int(24, u), int(8, u)],
            Some(a),
        );
        let init = Rvalue::Aggregate(hdr, vec![zero(Ty::Ptr), zero(u), zero(u)]);
        fb.push(b2, Stmt::Assign(deref(a, Ty::Agg(hdr)), init));
        b2
    };
    let b3 = match shape {
        Shape::Stored => {
            let data = Place {
                local: o,
                proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(0)].into(),
            };
            fb.push(b2, Stmt::Assign(data, Rvalue::Use(copy_local(a))));
            b2
        }
        Shape::Kept => fb.call(b2, Callee::Extern(keep), vec![copy_local(a)], None),
        _ => b2,
    };
    let [head, body, app, latch, exit] = [(); 5].map(|_| fb.block());
    fb.assign(b3, i, Rvalue::Use(zero(u)));
    fb.assign(b3, s, Rvalue::Use(zero(u)));
    fb.goto(b3, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    let mut at = body;
    for _ in 0..crate::append_versions::MAX_COPY_LOOP {
        let next = fb.block();
        fb.goto(at, next);
        at = next;
    }
    for x in [o, a] {
        fb.assign(at, l, Rvalue::Use(copy_place(len(x))));
        fb.assign(at, s, bin(BinOp::Add, copy_local(s), copy_local(l)));
    }
    fb.assign(at, r, bin(BinOp::Rem, copy_local(i), copy_local(m)));
    fb.assign(at, c, bin(BinOp::Eq, copy_local(r), zero(u)));
    fb.branch(at, c, app, latch);
    let after = fb.call(app, Callee::Func(append), vec![copy_local(a)], None);
    fb.goto(after, latch);
    fb.assign(latch, i, bin(BinOp::Add, copy_local(i), int(1, u)));
    fb.goto(latch, head);
    let done = if shape == Shape::Same {
        exit
    } else {
        fb.call(
            exit,
            Callee::Extern(free),
            vec![copy_local(a), int(24, u), int(8, u)],
            None,
        )
    };
    fb.ret(done, copy_local(s));
    let main = pb.add(fb.finish());
    (pb.finish(), main.0 as usize)
}

/// Runs the pass on `shape` and compares runs before and after it; returns how many blocks of
/// the loops read the other header's length (through `o`), and how many read `a`'s.
fn reads_in_loops(shape: Shape) -> (usize, usize) {
    let (before, main) = program(shape);
    let mut after = before.clone();
    let (aggs, externs) = (after.aggs.clone(), after.externs.clone());
    let appends: Vec<bool> = after.funcs.iter().map(crate::inline::is_append).collect();
    let kinds = Kinds::of(&aggs, &externs).with_appends(appends);
    assert!(run(&aggs, &kinds, &mut after.funcs[main]), "{shape:?}");
    assert_valid(&after);
    let run_it = |p: &Program, n: u64, m: u64| Interp::new(p, Heap).call_symbol("main", &[n, m]);
    for (n, m) in [(0, 1), (1, 1), (6, 2), (9, 1), (10, 3)] {
        assert_eq!(
            run_it(&after, n, m),
            run_it(&before, n, m),
            "{shape:?}: n = {n}, m = {m}"
        );
    }
    let f = &after.funcs[main];
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let loops = natural_loops(f, &preds, &doms).expect("reducible");
    let in_loop = |b: usize| loops.iter().any(|lp| lp.body[b]);
    // The locals `o` and `a` are the first two after the params.
    let reads_through = |x: u32| {
        (f.blocks.iter().enumerate())
            .filter(|(b, block)| {
                in_loop(*b) && block.stmts.iter().any(|s| {
                    let mut found = false;
                    stmt_operands(s, &mut |op| {
                        found |=
                            matches!(op, Operand::Copy(p) if p.local.0 == x && !p.proj.is_empty());
                    });
                    found
                })
            })
            .count()
    };
    (reads_through(2), reads_through(3))
}

#[test]
fn an_append_to_an_array_of_the_function_s_own_reads_only_it_again() {
    // `a`'s length is read again after the append; the other header's is read once, in front.
    assert_eq!(reads_in_loops(Shape::Fresh), (0, 1));
}

#[test]
fn an_array_whose_address_leaves_the_function_s_locals_reads_all_again() {
    for shape in [Shape::Stored, Shape::Kept] {
        assert_eq!(reads_in_loops(shape), (1, 1), "{shape:?}");
    }
}

#[test]
fn an_array_that_is_the_other_header_reads_it_again() {
    // `a = o`: the append changes the length read through `o` too.
    let (o, _) = reads_in_loops(Shape::Same);
    assert_eq!(o, 1);
}

/// Where `a`, the appended header's pointer, comes from or goes, for [`fresh::group`] directly.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Origin {
    /// `a = velt_heap_alloc(24, 8)`.
    Allocated,
    /// `a = p`, the function's pointer param.
    Param,
    /// `a = velt_heap_alloc(24, 8)`, and `q = &a` (its address taken).
    Addressed,
    /// `a = other()`, a call that is not the allocator.
    Returned,
}

/// `f(p)`: `a` made as `origin` says, then `append(a)`; `fresh::group` of `a`.
fn group_of(origin: Origin) -> Option<Vec<bool>> {
    let mut pb = ProgramBuilder::new();
    let u = Ty::U64;
    pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (u, 8), (u, 16)],
    );
    let alloc = pb.ext("velt_heap_alloc", &[u, u], Ty::Ptr, false);
    let other = pb.ext("other", &[], Ty::Ptr, false);
    let sym = format!("{}t", velt_vir::ARRAY_APPEND_PREFIX);
    let mut fb = FuncBuilder::internal(&sym, &[Ty::Ptr], Ty::Unit);
    let b = fb.block();
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let append = pb.add(fb.finish());
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr], Ty::Unit);
    let p = fb.param(0);
    let (a, q) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    let b0 = fb.block();
    let b1 = match origin {
        Origin::Param => {
            fb.assign(b0, a, Rvalue::Use(copy_local(p)));
            b0
        }
        Origin::Returned => fb.call(b0, Callee::Extern(other), vec![], Some(a)),
        Origin::Allocated | Origin::Addressed => {
            let args = vec![int(24, u), int(8, u)];
            fb.call(b0, Callee::Extern(alloc), args, Some(a))
        }
    };
    if origin == Origin::Addressed {
        fb.assign(b1, q, Rvalue::AddrOf(Place::local(a)));
    }
    let b2 = fb.call(b1, Callee::Func(append), vec![copy_local(a)], None);
    fb.ret(b2, Operand::Const(Const::Unit, Ty::Unit));
    pb.add(fb.finish());
    let p = pb.finish();
    let appends: Vec<bool> = p.funcs.iter().map(crate::inline::is_append).collect();
    let kinds = Kinds::of(&p.aggs, &p.externs).with_appends(appends);
    fresh::group(&kinds, &p.funcs[1], a)
}

#[test]
fn an_allocation_s_pointer_is_the_function_s_own() {
    assert!(group_of(Origin::Allocated).is_some());
}

#[test]
fn a_param_an_address_taken_or_another_call_s_result_may_be_anyone_s() {
    for origin in [Origin::Param, Origin::Addressed, Origin::Returned] {
        assert_eq!(group_of(origin), None, "{origin:?}");
    }
}
