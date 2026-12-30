//! Unit tests of threading the cases of a switch past a test of the switched value, on
//! hand-built VIR shaped like an inlined `switch (s.kind)` returning to a caller that tests
//! `s.kind` again.

use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{Program, Proj, Ty};

/// What the test changes in [`program`]'s function.
#[derive(Clone, Copy, PartialEq, Debug)]
enum With {
    Nothing,
    /// The join switches on the tag instead of comparing it.
    SwitchJoin,
    /// The join tests `!=`.
    NotEqual,
    /// A case writes through the other pointer param.
    WriteThrough,
    /// The join assigns the tag's pointer.
    PointerAssigned,
    /// A case fills memory.
    Filled,
    /// A case writes a local whose address is taken.
    TakenLocal,
    /// Two cases go to one block.
    SharedCase,
    /// The case block is also jumped to from the entry's other path.
    OtherPred,
    /// The comparison's result is read again after the branch.
    ResultReadAgain,
    /// The join has more statements than are copied.
    BigJoin,
    /// The join tests another field.
    OtherField,
    /// The join switches on another field.
    SwitchOnOtherField,
    /// The join's branch reads another `Bool` than the comparison's, which is read once later.
    OtherCondition,
}

/// `switch (*p).0 [0 => a, 1 => b], default d` where each sets `r` and jumps to
/// `join: t = t + r; c = (*p).0 == 1; branch c, yes, no`; `yes` returns `t + 100`, `no` returns
/// `t`. Returns the program and the blocks `a`, `b`, `d`, `yes`, `no`.
fn program(with: With) -> (Program, [BlockId; 5]) {
    let mut pb = ProgramBuilder::new();
    let shape = pb.agg("Shape", 16, 8, &[(Ty::U32, 0), (Ty::U32, 4), (Ty::I64, 8)]);
    let mut fb = FuncBuilder::internal("f", &[Ty::Ptr, Ty::Ptr], Ty::I64);
    let (p, q) = (fb.param(0), fb.param(1));
    let (r, t, c, x, a) = (
        fb.local(Ty::I64),
        fb.local(Ty::I64),
        fb.local(Ty::Bool),
        fb.local(Ty::I64),
        fb.local(Ty::Ptr),
    );
    let tag = |n: u32| Place {
        local: p,
        proj: [Proj::Deref(Ty::Agg(shape)), Proj::Field(n)].into(),
    };
    let blocks: Vec<BlockId> = (0..7).map(|_| fb.block()).collect();
    let [entry, ca, cb, cd, join, yes, no] = blocks[..] else {
        unreachable!()
    };
    fb.assign(entry, t, Rvalue::Use(int(0, Ty::I64)));
    fb.assign(entry, x, Rvalue::Use(int(0, Ty::I64)));
    if with == With::TakenLocal {
        fb.assign(entry, a, Rvalue::AddrOf(Place::local(x)));
    }
    let second = if with == With::SharedCase { ca } else { cb };
    fb.term(
        entry,
        Terminator::Switch {
            value: copy_place(tag(0)),
            cases: vec![(0, ca), (1, second)],
            default: cd,
        },
    );
    for (b, v) in [(ca, 10), (cb, 20), (cd, 30)] {
        fb.assign(b, r, Rvalue::Use(int(v, Ty::I64)));
        // The default (another tag) going on through `ca`.
        let next = if with == With::OtherPred && b == cd {
            ca
        } else {
            join
        };
        fb.goto(b, next);
    }
    match with {
        With::WriteThrough => fb.push(
            ca,
            Stmt::Assign(deref(q, Ty::U32), Rvalue::Use(int(1, Ty::U32))),
        ),
        With::Filled => fb.push(
            ca,
            Stmt::MemSet {
                dst: copy_local(q),
                byte: int(1, Ty::U8),
                len: int(4, Ty::U64),
            },
        ),
        With::TakenLocal => fb.assign(ca, x, Rvalue::Use(int(1, Ty::I64))),
        With::PointerAssigned => fb.assign(join, p, Rvalue::Use(copy_local(q))),
        With::BigJoin => {
            for _ in 0..MAX_COPIED {
                fb.assign(join, x, bin(BinOp::Add, copy_local(x), int(1, Ty::I64)));
            }
        }
        _ => {}
    }
    fb.assign(join, t, bin(BinOp::Add, copy_local(t), copy_local(r)));
    let tested = if matches!(with, With::OtherField | With::SwitchOnOtherField) {
        tag(1)
    } else {
        tag(0)
    };
    if matches!(with, With::SwitchJoin | With::SwitchOnOtherField) {
        fb.term(
            join,
            Terminator::Switch {
                value: copy_place(tested),
                cases: vec![(1, yes)],
                default: no,
            },
        );
    } else {
        let op = if with == With::NotEqual {
            BinOp::Ne
        } else {
            BinOp::Eq
        };
        fb.assign(join, c, bin(op, copy_place(tested), int(1, Ty::U32)));
        // Another `Bool`, set in the entry: the comparison then decides nothing.
        let cond = if with == With::OtherCondition {
            let d = fb.local(Ty::Bool);
            let p0 = copy_place(tag(0));
            fb.push(
                entry,
                Stmt::Assign(Place::local(d), bin(BinOp::Eq, p0, int(0, Ty::U32))),
            );
            d
        } else {
            c
        };
        fb.branch(join, cond, yes, no);
    }
    let sum = bin(BinOp::Add, copy_local(t), int(100, Ty::I64));
    fb.assign(yes, x, sum);
    // With `OtherCondition`, the comparison's result is read once too, but not by the branch.
    if matches!(with, With::ResultReadAgain | With::OtherCondition) {
        let read = Rvalue::Cast(copy_local(c), Ty::I64);
        fb.assign(yes, x, read);
    }
    fb.ret(yes, copy_local(x));
    fb.ret(no, copy_local(t));
    let f = fb.finish();
    pb.add(f);
    (pb.finish(), [ca, cb, cd, yes, no])
}

fn goes_to(f: &Function, b: BlockId) -> Option<BlockId> {
    match f.blocks[b.0 as usize].term {
        Terminator::Goto(to) => Some(to),
        _ => None,
    }
}

#[test]
fn each_case_goes_where_the_test_would() {
    for with in [With::Nothing, With::SwitchJoin, With::NotEqual] {
        let (mut p, [ca, cb, cd, yes, no]) = program(with);
        let f = &mut p.funcs[0];
        assert!(run(f), "{with:?}");
        let (zero, one) = match with {
            With::NotEqual => (yes, no),
            _ => (no, yes),
        };
        assert_eq!(goes_to(f, ca), Some(zero), "{with:?}");
        assert_eq!(goes_to(f, cb), Some(one), "{with:?}");
        // The default decides nothing.
        assert!(
            !matches!(goes_to(f, cd), Some(b) if b == yes || b == no),
            "{with:?}"
        );
        // The join's add came along, and the test did not.
        let copied = &f.blocks[ca.0 as usize].stmts;
        assert_eq!(copied.len(), 2, "{with:?}");
        assert!(!copied.iter().any(|s| matches!(
            s,
            Stmt::Assign(_, Rvalue::Binary(BinOp::Eq | BinOp::Ne, ..))
        )));
        assert_valid(&p);
    }
}

#[test]
fn a_case_or_join_that_may_change_the_tag_is_left() {
    for with in [
        With::WriteThrough,
        With::PointerAssigned,
        With::Filled,
        With::TakenLocal,
        With::SharedCase,
        With::OtherPred,
        With::ResultReadAgain,
        With::BigJoin,
        With::OtherField,
        With::SwitchOnOtherField,
        With::OtherCondition,
    ] {
        // The case of 0 (`ca`) is the one each changes; the case of 1 may still go on.
        let (mut p, [ca, ..]) = program(with);
        let f = &mut p.funcs[0];
        let before = format!("{:?}", f.blocks[ca.0 as usize]);
        run(f);
        assert_eq!(format!("{:?}", f.blocks[ca.0 as usize]), before, "{with:?}");
        assert_valid(&p);
    }
}

/// With source locations (a `-g` build), each copied statement keeps the location of the join's
/// statement it copies, and every block still has one location per statement and one for its
/// terminator (vir.rs invariant 8).
#[test]
fn copied_statements_keep_their_locations() {
    let (mut p, [ca, cb, ..]) = program(With::Nothing);
    let f = &mut p.funcs[0];
    let at = |line: u32| {
        Some(SrcLoc {
            file: 0,
            line,
            col: 1,
        })
    };
    f.locs = (f.blocks.iter().enumerate())
        .map(|(bi, b)| {
            (0..=b.stmts.len())
                .map(|si| at(100 * bi as u32 + si as u32))
                .collect()
        })
        .collect();
    let join = goes_to(f, ca).expect("a case jumps to the join");
    let join_locs = f.locs[join.0 as usize].clone();
    let before = [ca, cb].map(|c| f.blocks[c.0 as usize].stmts.len());
    assert!(run(f));
    for (bi, b) in f.blocks.iter().enumerate() {
        assert_eq!(f.locs[bi].len(), b.stmts.len() + 1, "bb{bi}");
    }
    for (case, had) in [ca, cb].into_iter().zip(before) {
        let locs = &f.locs[case.0 as usize];
        let n = f.blocks[case.0 as usize].stmts.len();
        assert!(
            n > had,
            "the join's statements were copied into bb{}",
            case.0
        );
        assert_eq!(&locs[had..n], &join_locs[..n - had], "bb{}", case.0);
    }
}
