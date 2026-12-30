//! Unit tests for a check of an index that is one of two checked ones (`union`'s `big`, either
//! `ra` or `rb`), against an array length read through a pointer at each check.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BlockId, Callee, Local, Program};

/// What happens between the first two checks and the third, or how the third's index is made.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// `big = sel ? a : b`, as written.
    Plain,
    /// `x = a` before `a` is checked, and `big = sel ? x : b`.
    CopiedEarly,
    /// A store of an element (through a pointer into the data buffer) after the checks.
    ElementStore,
    /// A store of 1 into the header's length after the checks.
    HeaderStore,
    /// The header's local assigned whole (its length becomes 1) after the checks.
    HeaderAssigned,
    /// The header's local's length field assigned, not through the pointer.
    HeaderPart,
    /// A field of a struct of floats whose address is taken (an inlined method's `this`).
    Floats,
    /// The same of a struct with a pointer, which may hold a header.
    WithPointer,
    /// A `memset` of the header (its length becomes 0) after the checks.
    HeaderFill,
    /// A call that stores 1 into the length after the checks.
    Call,
    /// `a = a + 1` after the checks.
    Reassigned,
    /// `x = a` before `a` is checked; after the checks, when `sel`, `x = d` and `d` is checked;
    /// then `big = x`, which is `a` on one path and `d` on the other, both checked.
    Replaced,
    /// `Replaced`, with no check of `d`.
    ReplacedUnchecked,
    /// `big = sel ? a : d`, with `d` never checked.
    Unchecked,
    /// `h = &other` after the checks: the third check reads another header's length (1).
    PointerAssigned,
    /// All three checks compare with `len` (not a read of the header, which a call forgets);
    /// `a = nine()` (9) after the checks.
    CallResult,
    /// `a = d` (a copy) after the checks, with `d` never checked: `a`'s own fact goes.
    CopiedOver,
    /// After the checks, a store whose check of `a` (decided) fails to a call that shrinks the
    /// array, as a store at the length appends with `push`, then joins.
    AppendPath,
    /// `AppendPath`, with the store's index `d`, never checked: the call's path is live.
    AppendUnchecked,
}

/// `main(len, a, b, d, sel)`: an array header of length `len` read through `h`; returns 101 or
/// 102 when `a` or `b` is not below the length, 103 when `big` is not, else 7.
fn program(shape: Shape) -> (Program, BlockId) {
    let mut pb = ProgramBuilder::new();
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)],
    );
    let len_of = |h: Local| Place {
        local: h,
        proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(1)].into(),
    };
    let data_of = |h: Local| Place {
        local: h,
        proj: [Proj::Deref(Ty::Agg(hdr)), Proj::Field(0)].into(),
    };
    let floats = pb.agg("Vec3", 24, 8, &[(Ty::F64, 0), (Ty::F64, 8), (Ty::F64, 16)]);
    let with_pointer = pb.agg("Named", 24, 8, &[(Ty::Ptr, 0), (Ty::F64, 8), (Ty::F64, 16)]);
    let shrink = {
        let mut fb = FuncBuilder::internal("shrink", &[Ty::Ptr], Ty::Unit);
        let b = fb.block();
        fb.push(
            b,
            Stmt::Assign(len_of(fb.param(0)), Rvalue::Use(int(1, Ty::U64))),
        );
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(fb.finish())
    };
    let nine = {
        let mut fb = FuncBuilder::internal("nine", &[], Ty::I32);
        let b = fb.block();
        fb.ret(b, int(9, Ty::I32));
        pb.add(fb.finish())
    };
    let params = [Ty::U64, Ty::I32, Ty::I32, Ty::I32, Ty::Bool];
    let mut fb = FuncBuilder::export("main", &params, Ty::U64);
    let (len, mut a, b, d, sel) = (
        fb.param(0),
        fb.param(1),
        fb.param(2),
        fb.param(3),
        fb.param(4),
    );
    let (hv, h, buf) = (fb.local(Ty::Agg(hdr)), fb.local(Ty::Ptr), fb.local(Ty::U64));
    let [c1, c2, mid, then, els, c3, ok]: [BlockId; 7] = std::array::from_fn(|_| fb.block());
    let fails: Vec<BlockId> = (0..3).map(|_| fb.block()).collect();
    fb.assign(c1, h, Rvalue::AddrOf(Place::local(hv)));
    fb.push(
        c1,
        Stmt::Assign(data_of(h), Rvalue::AddrOf(Place::local(buf))),
    );
    fb.push(c1, Stmt::Assign(len_of(h), Rvalue::Use(copy_local(len))));
    let other = fb.local(Ty::Agg(hdr));
    if shape == Shape::PointerAssigned {
        let other_len = Place {
            local: other,
            proj: [Proj::Field(1)].into(),
        };
        fb.push(c1, Stmt::Assign(other_len, Rvalue::Use(int(1, Ty::U64))));
    }
    // The checks compare with `len` itself, which no call can change. Two comparisons of a signed
    // index with the header's length read twice, left unused, open the pass's gate
    // (`has_repeated_read_check`).
    let once = (shape == Shape::CallResult).then_some(len);
    if once.is_some() {
        for _ in 0..2 {
            let (cast, l, c) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
            fb.assign(c1, cast, Rvalue::Cast(copy_local(b), Ty::U64));
            fb.assign(c1, l, Rvalue::Use(copy_place(len_of(h))));
            fb.assign(c1, c, bin(BinOp::Lt, copy_local(cast), copy_local(l)));
        }
    }
    let replaced = matches!(shape, Shape::Replaced | Shape::ReplacedUnchecked);
    if shape == Shape::CopiedEarly || replaced {
        let x = fb.local(Ty::I32);
        fb.assign(c1, x, Rvalue::Use(copy_local(a)));
        a = x;
    }
    // `lt (cast ix as u64), (*h).1` at the end of `blk`, failing to `fail` (the cast through a
    // copy, as lowered).
    let check = |fb: &mut FuncBuilder, blk: BlockId, ix: Local, next: BlockId, fail: BlockId| {
        let (cast, u) = (fb.local(Ty::U64), fb.local(Ty::U64));
        let (l, c) = (fb.local(Ty::U64), fb.local(Ty::Bool));
        fb.assign(blk, cast, Rvalue::Cast(copy_local(ix), Ty::U64));
        fb.assign(blk, u, Rvalue::Use(copy_local(cast)));
        let read = match once {
            Some(n) => copy_local(n),
            None => copy_place(len_of(h)),
        };
        fb.assign(blk, l, Rvalue::Use(read));
        fb.assign(blk, c, bin(BinOp::Lt, copy_local(u), copy_local(l)));
        fb.branch(blk, c, next, fail);
    };
    let first = if shape == Shape::CopiedEarly || replaced {
        fb.param(1)
    } else {
        a
    };
    check(&mut fb, c1, first, c2, fails[0]);
    check(&mut fb, c2, b, mid, fails[1]);
    let mut split = mid;
    match shape {
        Shape::ElementStore => {
            let e = fb.local(Ty::Ptr);
            fb.assign(
                mid,
                e,
                bin(BinOp::PtrAdd, copy_place(data_of(h)), int(0, Ty::U64)),
            );
            fb.push(
                mid,
                Stmt::Assign(deref(e, Ty::I32), Rvalue::Use(int(5, Ty::I32))),
            );
        }
        Shape::HeaderStore => {
            fb.push(mid, Stmt::Assign(len_of(h), Rvalue::Use(int(1, Ty::U64))));
        }
        Shape::HeaderAssigned => fb.assign(
            mid,
            hv,
            Rvalue::Aggregate(
                hdr,
                vec![copy_place(data_of(h)), int(1, Ty::U64), int(1, Ty::U64)],
            ),
        ),
        Shape::HeaderPart => fb.push(
            mid,
            Stmt::Assign(
                Place {
                    local: hv,
                    proj: [Proj::Field(1)].into(),
                },
                Rvalue::Use(int(1, Ty::U64)),
            ),
        ),
        Shape::Floats | Shape::WithPointer => {
            let agg = if shape == Shape::Floats {
                floats
            } else {
                with_pointer
            };
            let (s, this) = (fb.local(Ty::Agg(agg)), fb.local(Ty::Ptr));
            fb.assign(mid, this, Rvalue::AddrOf(Place::local(s)));
            fb.push(
                mid,
                Stmt::Assign(
                    Place {
                        local: s,
                        proj: [Proj::Field(1)].into(),
                    },
                    Rvalue::Use(Operand::Const(Const::Float(1.0), Ty::F64)),
                ),
            );
        }
        Shape::HeaderFill => fb.push(
            mid,
            Stmt::MemSet {
                dst: copy_local(h),
                byte: int(0, Ty::U8),
                len: int(24, Ty::U64),
            },
        ),
        Shape::Call => {
            split = fb.call(mid, Callee::Func(shrink), vec![copy_local(h)], None);
        }
        Shape::Reassigned => {
            fb.assign(mid, a, bin(BinOp::Add, copy_local(a), int(1, Ty::I32)));
        }
        Shape::PointerAssigned => fb.assign(mid, h, Rvalue::AddrOf(Place::local(other))),
        Shape::CallResult => {
            split = fb.call(mid, Callee::Func(nine), vec![], Some(a));
        }
        Shape::CopiedOver => fb.assign(mid, a, Rvalue::Use(copy_local(d))),
        Shape::AppendPath | Shape::AppendUnchecked => {
            let ix = if shape == Shape::AppendPath { a } else { d };
            let (store, grow, join) = (fb.block(), fb.block(), fb.block());
            check(&mut fb, mid, ix, store, grow);
            let e = fb.local(Ty::Ptr);
            fb.assign(
                store,
                e,
                bin(BinOp::PtrAdd, copy_place(data_of(h)), int(0, Ty::U64)),
            );
            fb.push(
                store,
                Stmt::Assign(deref(e, Ty::I32), Rvalue::Use(int(5, Ty::I32))),
            );
            fb.goto(store, join);
            let grown = fb.call(grow, Callee::Func(shrink), vec![copy_local(h)], None);
            fb.goto(grown, join);
            split = join;
        }
        _ => {}
    }
    fb.branch(split, sel, then, els);
    let big = fb.local(Ty::I32);
    if replaced {
        fb.assign(then, a, Rvalue::Use(copy_local(d)));
        if shape == Shape::Replaced {
            let checked = fb.block();
            check(&mut fb, then, a, checked, fails[1]);
            fb.goto(checked, c3);
        } else {
            fb.goto(then, c3);
        }
        fb.assign(c3, big, Rvalue::Use(copy_local(a)));
    } else {
        fb.assign(then, big, Rvalue::Use(copy_local(a)));
        fb.goto(then, c3);
        let other = if shape == Shape::Unchecked { d } else { b };
        fb.assign(els, big, Rvalue::Use(copy_local(other)));
    }
    fb.goto(els, c3);
    check(&mut fb, c3, big, ok, fails[2]);
    fb.ret(ok, int(7, Ty::U64));
    for (i, f) in fails.iter().enumerate() {
        fb.ret(*f, int(101 + i as i128, Ty::U64));
    }
    pb.add(fb.finish());
    (pb.finish(), c3)
}

fn run_main(p: &Program, args: &[u64]) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp.call_symbol("main", args).expect("main returns")
}

/// Runs `shape` before and after the pass on lengths and indices at the edges (negative ones
/// too, which are huge as `u64`); returns what the third check was decided to.
fn decide_and_compare(shape: Shape) -> Option<bool> {
    let (orig, c3) = program(shape);
    let mut p = orig.clone();
    let aggs = p.aggs.clone();
    let main = p.funcs.len() - 1;
    run(&aggs, &mut p.funcs[main]);
    assert_valid(&p);
    let ixs = [-1i32, 0, 1, 2, 3, i32::MIN, i32::MAX].map(|v| v as i64 as u64);
    for len in [0u64, 1, 2, 3, 4] {
        for &a in &ixs {
            for &b in &ixs {
                for (d, sel) in [(ixs[0], 0), (ixs[0], 1), (ixs[2], 0), (ixs[4], 1)] {
                    let args = [len, a, b, d, sel];
                    assert_eq!(
                        run_main(&p, &args),
                        run_main(&orig, &args),
                        "{shape:?}: len {len}, a {a}, b {b}, d {d}, sel {sel}"
                    );
                }
            }
        }
    }
    match &p.funcs[main].blocks[c3.0 as usize].term {
        Terminator::Branch {
            cond: Operand::Const(Const::Bool(v), _),
            ..
        } => Some(*v),
        _ => None,
    }
}

#[test]
fn one_of_two_checked_indices_needs_no_check() {
    assert_eq!(decide_and_compare(Shape::Plain), Some(true));
}

#[test]
fn a_copy_made_before_its_check_carries_the_fact() {
    assert_eq!(decide_and_compare(Shape::CopiedEarly), Some(true));
}

#[test]
fn one_index_checked_as_two_values_needs_no_check() {
    assert_eq!(decide_and_compare(Shape::Replaced), Some(true));
}

#[test]
fn an_element_store_keeps_the_length() {
    assert_eq!(decide_and_compare(Shape::ElementStore), Some(true));
}

#[test]
fn a_decided_check_s_failure_path_reaches_no_join() {
    // The store's own check of `a` is decided, so its append path never runs; with `d` it may.
    assert_eq!(decide_and_compare(Shape::AppendPath), Some(true));
    assert_eq!(decide_and_compare(Shape::AppendUnchecked), None);
}

#[test]
fn a_store_into_a_local_without_room_for_a_header_keeps_the_length() {
    assert_eq!(decide_and_compare(Shape::Floats), Some(true));
}

#[test]
fn a_write_of_the_length_keeps_the_check() {
    for shape in [
        Shape::HeaderStore,
        Shape::HeaderAssigned,
        Shape::HeaderPart,
        Shape::HeaderFill,
        Shape::Call,
        Shape::WithPointer,
        Shape::PointerAssigned,
    ] {
        assert_eq!(decide_and_compare(shape), None, "{shape:?}");
    }
}

#[test]
fn a_reassigned_or_unchecked_index_keeps_the_check() {
    for shape in [
        Shape::Reassigned,
        Shape::Unchecked,
        Shape::ReplacedUnchecked,
        Shape::CallResult,
        Shape::CopiedOver,
    ] {
        assert_eq!(decide_and_compare(shape), None, "{shape:?}");
    }
}

/// The facts of a join of two states, either way round: one where term 1 has the value `val` and
/// only `one` is known, and one where `other` is.
fn joined(val: domain::Val, one: domain::Fact, other: domain::Fact) -> Vec<domain::Fact> {
    let mut a = State {
        facts: vec![one],
        ..State::default()
    };
    a.vals.insert(1, val);
    let b = State {
        facts: vec![other],
        ..State::default()
    };
    let (ab, ba) = (meet(&a, &b), meet(&b, &a));
    assert_eq!(ab, ba);
    ab.facts
}

#[test]
fn a_join_keeps_the_facts_of_a_copy() {
    let fact = |x: Option<u32>, k, y| domain::Fact { x, k, y };
    let val = |lo, hi| domain::Val {
        base: Some(5),
        lo,
        hi,
    };
    // 1 is 5: what is known of 5 is known of 1, on either side of a fact, at the smaller constant.
    let index = fact(Some(1), 1, 9);
    assert_eq!(joined(val(0, 0), fact(Some(5), 3, 9), index), [index]);
    let length = fact(Some(8), 2, 1);
    assert_eq!(joined(val(0, 0), fact(Some(8), 2, 5), length), [length]);
    // 1 is past 5, or may be: 5 being below the length says nothing of 1.
    assert_eq!(joined(val(1, 1), fact(Some(5), 1, 9), index), []);
    assert_eq!(joined(val(0, 1), fact(Some(5), 1, 9), index), []);
    assert_eq!(joined(val(-1, 0), fact(Some(8), 2, 5), length), []);
}

#[test]
fn only_checks_of_signed_indices_are_worth_the_pass() {
    let (p, _) = program(Shape::Plain);
    let mut f = p.funcs.into_iter().last().expect("main");
    assert!(has_repeated_read_check(&f));
    for l in &mut f.locals {
        if l.ty == Ty::I32 {
            l.ty = Ty::U32;
        }
    }
    assert!(!has_repeated_read_check(&f));
}
