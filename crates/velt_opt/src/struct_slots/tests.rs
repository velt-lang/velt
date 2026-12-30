//! Unit tests for `struct_slots` on hand-built VIR: what an inlined callee's struct result
//! leaves behind, and the uses that must keep the slots.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, Program, Terminator};

fn run_main(p: &Program, args: &[u64]) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp.call_symbol("main", args).expect("program runs")
}

/// `l` viewed as `agg`, at its field `n`.
fn view(l: Local, agg: AggId, n: u32) -> Place {
    Place {
        local: l,
        proj: [Proj::Cast(agg), Proj::Field(n)].into(),
    }
}

/// The field `n` of the `agg` behind `p`.
fn through(p: Local, agg: AggId, n: u32) -> Place {
    Place {
        local: p,
        proj: [Proj::Deref(Ty::Agg(agg)), Proj::Field(n)].into(),
    }
}

/// What else the program does with the value or a slot.
#[derive(Clone, Copy, PartialEq)]
enum Extra {
    Nothing,
    /// The slot's bytes read as another struct.
    OtherStruct,
    /// The pointer to the slot copied.
    PointerCopied,
    /// A field's address taken.
    FieldAddress,
    /// The value stored in memory that is no slot.
    StoredElsewhere,
}

/// `(s as pair) = { x, y }; v = *(&s) as v128; *(&t) as v128 = v; return t.0 + t.1 * 3`, and
/// the two slots.
fn round_trip(extra: Extra) -> (Program, [Local; 2]) {
    let mut pb = ProgramBuilder::new();
    let pair = pb.agg("pair", 16, 8, &[(Ty::I64, 0), (Ty::I64, 8)]);
    let other = pb.agg("other", 16, 8, &[(Ty::U64, 0), (Ty::U64, 8)]);
    let slot = pb.agg("v128 slot", 16, 8, &[(Ty::V128, 0)]);
    let wide = pb.agg("wide", 32, 8, &[(Ty::V128, 0), (Ty::V128, 16)]);
    let mut fb = FuncBuilder::export("main", &[Ty::I64, Ty::I64], Ty::I64);
    let (x, y) = (fb.param(0), fb.param(1));
    let (s, t) = (fb.local(Ty::Agg(slot)), fb.local(Ty::Agg(slot)));
    let (p, q, r) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    let (v, w) = (fb.local(Ty::V128), fb.local(Ty::Agg(wide)));
    let (a, b, c, d) = (
        fb.local(Ty::I64),
        fb.local(Ty::I64),
        fb.local(Ty::I64),
        fb.local(Ty::I64),
    );
    let blk = fb.block();
    let as_pair = Place {
        local: s,
        proj: [Proj::Cast(pair)].into(),
    };
    fb.assign(blk, p, Rvalue::AddrOf(as_pair.clone()));
    let made = Rvalue::Aggregate(pair, vec![copy_local(x), copy_local(y)]);
    fb.push(blk, Stmt::Assign(as_pair, made));
    fb.assign(blk, v, Rvalue::Use(copy_place(deref(p, Ty::V128))));
    fb.assign(blk, q, Rvalue::AddrOf(Place::local(t)));
    fb.push(
        blk,
        Stmt::Assign(deref(q, Ty::V128), Rvalue::Use(copy_local(v))),
    );
    match extra {
        Extra::Nothing => {}
        Extra::OtherStruct => {
            let u = fb.local(Ty::U64);
            fb.assign(blk, u, Rvalue::Use(copy_place(view(s, other, 0))));
        }
        Extra::PointerCopied => fb.assign(blk, r, Rvalue::Use(copy_local(q))),
        Extra::FieldAddress => fb.assign(blk, r, Rvalue::AddrOf(through(q, pair, 1))),
        Extra::StoredElsewhere => {
            fb.push(blk, Stmt::Assign(field(w, 1), Rvalue::Use(copy_local(v))));
        }
    }
    fb.assign(blk, a, Rvalue::Use(copy_place(through(q, pair, 0))));
    fb.assign(blk, b, Rvalue::Use(copy_place(through(q, pair, 1))));
    fb.assign(blk, c, bin(BinOp::Mul, copy_local(b), int(3, Ty::I64)));
    fb.assign(blk, d, bin(BinOp::Add, copy_local(a), copy_local(c)));
    fb.term(blk, Terminator::Return(copy_local(d)));
    pb.add(fb.finish());
    (pb.finish(), [s, t])
}

#[test]
fn a_round_trip_is_the_struct_again_and_splits() {
    let (original, slots) = round_trip(Extra::Nothing);
    assert_valid(&original);
    let mut p = original.clone();
    let aggs = p.aggs.clone();
    assert!(run(&aggs, &mut p.funcs[0]));
    assert_valid(&p);
    assert_eq!(run_main(&original, &[5, 7]), 26);
    assert_eq!(run_main(&p, &[5, 7]), 26, "{p}");
    // The slots' addresses went with the pointers, so the same round's `sroa` splits them.
    assert!(crate::sroa::run(&aggs, &mut p.funcs[0]));
    assert_valid(&p);
    assert_eq!(run_main(&p, &[5, 7]), 26, "{p}");
    let mut left = false;
    places_mut(&mut p.funcs[0], &mut |x| left |= slots.contains(&x.local));
    assert!(!left, "{p}");
}

#[test]
fn any_other_use_keeps_the_slots() {
    for extra in [
        Extra::OtherStruct,
        Extra::PointerCopied,
        Extra::FieldAddress,
        Extra::StoredElsewhere,
    ] {
        let (original, _) = round_trip(extra);
        assert_valid(&original);
        let mut p = original.clone();
        let aggs = p.aggs.clone();
        assert!(!run(&aggs, &mut p.funcs[0]), "{p}");
        assert_eq!(p.to_string(), original.to_string());
    }
}

#[test]
fn a_call_s_result_keeps_its_slot() {
    // v = make(); *(&t) as v128 = v; return t.0: `make` is not inlined.
    let mut pb = ProgramBuilder::new();
    let pair = pb.agg("pair", 16, 8, &[(Ty::I64, 0), (Ty::I64, 8)]);
    let slot = pb.agg("v128 slot", 16, 8, &[(Ty::V128, 0)]);
    let make = pb.reserve();
    let mut fb = FuncBuilder::internal("make", &[], Ty::V128);
    let (s, v) = (fb.local(Ty::Agg(slot)), fb.local(Ty::V128));
    let b = fb.block();
    fb.push(
        b,
        Stmt::Assign(
            Place {
                local: s,
                proj: [Proj::Cast(pair)].into(),
            },
            Rvalue::Aggregate(pair, vec![int(4, Ty::I64), int(5, Ty::I64)]),
        ),
    );
    fb.assign(b, v, Rvalue::Use(copy_place(field(s, 0))));
    fb.ret(b, copy_local(v));
    pb.set(make, fb.finish());
    let mut fb = FuncBuilder::export("main", &[], Ty::I64);
    let (t, q) = (fb.local(Ty::Agg(slot)), fb.local(Ty::Ptr));
    let (v, a) = (fb.local(Ty::V128), fb.local(Ty::I64));
    let b = fb.block();
    let next = fb.call(b, velt_vir::vir::Callee::Func(make), vec![], Some(v));
    fb.assign(next, q, Rvalue::AddrOf(Place::local(t)));
    fb.push(
        next,
        Stmt::Assign(deref(q, Ty::V128), Rvalue::Use(copy_local(v))),
    );
    fb.assign(next, a, Rvalue::Use(copy_place(through(q, pair, 1))));
    fb.ret(next, copy_local(a));
    pb.add(fb.finish());
    let mut p = pb.finish();
    assert_valid(&p);
    let aggs = p.aggs.clone();
    for f in &mut p.funcs {
        assert!(!run(&aggs, f));
    }
}
