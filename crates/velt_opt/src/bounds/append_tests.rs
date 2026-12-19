//! Unit tests for array headers held in a local (an array a function made): their fields as
//! terms, what an append's call keeps of them, and the values a header is built from.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BlockId, Callee, Local, Program};

/// What happens between the first check and the last.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// A store at index `j`, or at the length an append's call (`xs[j] = 5`), then `i` checked
    /// again: the append grows the length, so `i` is still below it.
    Append,
    /// `Append`, with the call's function not an append (it shrinks the array).
    Shrink,
    /// The length compared below `m` first (`len < m`), then the append, then the same
    /// comparison again: the append may have made it `m`.
    UpperBound,
    /// The header's length field written directly (`hv.1 = m`, a value it knows nothing of).
    LengthWritten,
    /// `LengthWritten`, with no append (a write at the length panics): the header's address is
    /// never taken, so only a write of the local itself changes its fields.
    InPlace,
    /// The header built anew (`hv = { data, m, m }`).
    Rebuilt,
    /// No first check against the header: `i` checked against `len`, which the header was
    /// built with.
    BuiltFrom,
}

/// `main(len, i, j, m)`: an array header `hv = { &buf, len, len }` in a local; returns 101 when
/// `i` is not below its length at the first check, 102 when `j` is neither below it nor at it,
/// 103 at the last check (`i`, or for `UpperBound` the length, not below the bound), else 7.
fn program(shape: Shape) -> (Program, BlockId, usize) {
    let mut pb = ProgramBuilder::new();
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)],
    );
    let len_through = |p: Local| Place {
        local: p,
        proj: vec![Proj::Deref(Ty::Agg(hdr)), Proj::Field(1)],
    };
    // The append grows the length by one; the other function sets it to 0.
    let (symbol, grows) = match shape {
        Shape::Shrink => ("shrink", false),
        _ => ("_Garray_append_9i32_5b_5d", true),
    };
    let callee = {
        let mut fb = FuncBuilder::internal(symbol, &[Ty::Ptr, Ty::I32], Ty::Unit);
        let b = fb.block();
        let p = fb.param(0);
        let n = fb.local(Ty::U64);
        let v = if grows {
            fb.assign(b, n, Rvalue::Use(copy_place(len_through(p))));
            bin(BinOp::Add, copy_local(n), int(1, Ty::U64))
        } else {
            Rvalue::Use(int(0, Ty::U64))
        };
        fb.push(b, Stmt::Assign(len_through(p), v));
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(fb.finish())
    };
    let params = [Ty::U64, Ty::I32, Ty::I32, Ty::U64];
    let mut fb = FuncBuilder::export("main", &params, Ty::U64);
    let (len, i, j, m) = (fb.param(0), fb.param(1), fb.param(2), fb.param(3));
    let (hv, buf, data) = (fb.local(Ty::Agg(hdr)), fb.local(Ty::U64), fb.local(Ty::Ptr));
    let [c1, mid, store, grow, join, ok]: [BlockId; 6] = std::array::from_fn(|_| fb.block());
    let fails: Vec<BlockId> = (0..3).map(|_| fb.block()).collect();
    fb.assign(c1, data, Rvalue::AddrOf(Place::local(buf)));
    fb.assign(
        c1,
        hv,
        Rvalue::Aggregate(
            hdr,
            vec![copy_local(data), copy_local(len), copy_local(len)],
        ),
    );
    // `lt (cast ix as u64), hv.1` (or `against`) at the end of `blk`.
    let check = |fb: &mut FuncBuilder, blk: BlockId, ix: Local, against: Option<Local>| {
        let (u, l, c) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
        fb.assign(blk, u, Rvalue::Cast(copy_local(ix), Ty::U64));
        let read = match against {
            Some(n) => copy_local(n),
            None => copy_place(field(hv, 1)),
        };
        fb.assign(blk, l, Rvalue::Use(read));
        fb.assign(blk, c, bin(BinOp::Lt, copy_local(u), copy_local(l)));
        (u, l, c)
    };
    // `lt hv.1, m` at the end of `blk`.
    let below_m = |fb: &mut FuncBuilder, blk: BlockId| {
        let (l, c) = (fb.local(Ty::U64), fb.local(Ty::Bool));
        fb.assign(blk, l, Rvalue::Use(copy_place(field(hv, 1))));
        fb.assign(blk, c, bin(BinOp::Lt, copy_local(l), copy_local(m)));
        c
    };
    // The first check. `UpperBound`'s compares no index, so an unused comparison of one with the
    // length opens the pass's gate (`has_repeated_read_check`), as `j`'s check would.
    let c = match shape {
        Shape::UpperBound => {
            check(&mut fb, c1, j, None);
            below_m(&mut fb, c1)
        }
        Shape::BuiltFrom => check(&mut fb, c1, i, Some(len)).2,
        _ => check(&mut fb, c1, i, None).2,
    };
    fb.branch(c1, c, mid, fails[0]);
    // `xs[j] = 5`: a store below the length, an append at it, else a panic (102).
    let (ju, jl, jc) = check(&mut fb, mid, j, None);
    fb.branch(mid, jc, store, grow);
    let e = fb.local(Ty::Ptr);
    fb.assign(
        store,
        e,
        bin(BinOp::PtrAdd, copy_place(field(hv, 0)), int(0, Ty::U64)),
    );
    fb.push(
        store,
        Stmt::Assign(deref(e, Ty::I32), Rvalue::Use(int(5, Ty::I32))),
    );
    fb.goto(store, join);
    let at = fb.local(Ty::Bool);
    fb.assign(grow, at, bin(BinOp::Eq, copy_local(ju), copy_local(jl)));
    let (append, past) = (fb.block(), fails[1]);
    fb.branch(grow, at, append, past);
    if shape == Shape::InPlace {
        // No append: the header's address is never taken.
        fb.goto(append, fails[1]);
    } else {
        let a = fb.local(Ty::Ptr);
        fb.assign(append, a, Rvalue::AddrOf(Place::local(hv)));
        let grown = fb.call(
            append,
            Callee::Func(callee),
            vec![copy_local(a), int(5, Ty::I32)],
            None,
        );
        fb.goto(grown, join);
    }
    let last = fb.block();
    match shape {
        Shape::LengthWritten | Shape::InPlace => fb.push(
            join,
            Stmt::Assign(field(hv, 1), Rvalue::Use(copy_local(m))),
        ),
        Shape::Rebuilt => fb.assign(
            join,
            hv,
            Rvalue::Aggregate(hdr, vec![copy_local(data), copy_local(m), copy_local(m)]),
        ),
        _ => {}
    }
    fb.goto(join, last);
    let c = match shape {
        Shape::UpperBound => below_m(&mut fb, last),
        _ => check(&mut fb, last, i, None).2,
    };
    fb.branch(last, c, ok, fails[2]);
    fb.ret(ok, int(7, Ty::U64));
    for (k, f) in fails.iter().enumerate() {
        fb.ret(*f, int(101 + k as i128, Ty::U64));
    }
    pb.add(fb.finish());
    let p = pb.finish();
    let main = p.funcs.len() - 1;
    (p, last, main)
}

fn run_main(p: &Program, args: &[u64]) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp.call_symbol("main", args).expect("main returns")
}

/// Runs `shape` before and after the pass (told which functions append when `known`) on
/// lengths and indices at the edges; returns what the last check was decided to.
fn decide_and_compare(shape: Shape, known: bool) -> Option<bool> {
    let (orig, last, main) = program(shape);
    let mut p = orig.clone();
    let aggs = p.aggs.clone();
    let appends: Vec<bool> = p.funcs.iter().map(crate::inline::is_append).collect();
    let appends = if known { appends } else { vec![] };
    run_with(&aggs, &appends, &mut p.funcs[main]);
    assert_valid(&p);
    let ixs = [-1i32, 0, 1, 2, 3, i32::MAX].map(|v| v as i64 as u64);
    for len in [0u64, 1, 2, 3] {
        for &i in &ixs {
            for &j in &ixs {
                for m in [0u64, 1, 2, 3, 4] {
                    let args = [len, i, j, m];
                    assert_eq!(
                        run_main(&p, &args),
                        run_main(&orig, &args),
                        "{shape:?}: len {len}, i {i}, j {j}, m {m}"
                    );
                }
            }
        }
    }
    match &p.funcs[main].blocks[last.0 as usize].term {
        Terminator::Branch {
            cond: Operand::Const(Const::Bool(v), _),
            ..
        } => Some(*v),
        _ => None,
    }
}

#[test]
fn an_append_keeps_an_index_below_the_length() {
    assert_eq!(decide_and_compare(Shape::Append, true), Some(true));
}

#[test]
fn a_call_not_known_as_an_append_forgets_the_length() {
    assert_eq!(decide_and_compare(Shape::Append, false), None);
    assert_eq!(decide_and_compare(Shape::Shrink, true), None);
}

#[test]
fn an_append_forgets_what_bounded_the_length_from_above() {
    assert_eq!(decide_and_compare(Shape::UpperBound, true), None);
}

#[test]
fn a_header_written_or_built_again_forgets_its_length() {
    assert_eq!(decide_and_compare(Shape::LengthWritten, true), None);
    assert_eq!(decide_and_compare(Shape::InPlace, true), None);
    assert_eq!(decide_and_compare(Shape::Rebuilt, true), None);
}

#[test]
fn a_header_s_length_is_what_it_was_built_with() {
    assert_eq!(decide_and_compare(Shape::BuiltFrom, true), Some(true));
}
