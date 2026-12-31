//! Unit tests for threading jumps into tag tests, on hand-built VIR shaped like an inlined
//! throwing callee's two returns joining at its caller's check of the result.

use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{AggId, Program};

/// What else the throwing return does after storing its tag.
#[derive(Clone, Copy, PartialEq)]
enum After {
    Nothing,
    /// Stores the error payload (field 1 of an error view of the result).
    Payload,
    /// Overwrites the whole result.
    Whole,
    /// The tag's value is read again after the test.
    TagReadLater,
}

/// `if (p) { res.0 = 1; … } else { res.0 = 0 }; t = res.0; c = t != 0; branch c, err, ok`;
/// `err` returns 1, `ok` returns 2. With `address_taken`, `&res` is taken first.
fn program(after: After, address_taken: bool) -> (Program, usize) {
    let mut pb = ProgramBuilder::new();
    let res = pb.agg("Result", 16, 8, &[(Ty::U8, 0), (Ty::I64, 8)]);
    let err_view = pb.agg("Result::Err", 16, 8, &[(Ty::U8, 0), (Ty::I64, 8)]);
    let mut fb = FuncBuilder::internal("f", &[Ty::Bool], Ty::I64);
    let p = fb.param(0);
    let r = fb.local(Ty::Agg(res));
    let (t, c, a) = (fb.local(Ty::U8), fb.local(Ty::Bool), fb.local(Ty::Ptr));
    let blocks: Vec<BlockId> = (0..6).map(|_| fb.block()).collect();
    let [entry, throws, returns, test, err, ok] = blocks[..] else {
        unreachable!()
    };
    if address_taken {
        fb.assign(entry, a, Rvalue::AddrOf(Place::local(r)));
    }
    fb.branch(entry, p, throws, returns);
    fb.push(
        throws,
        Stmt::Assign(field(r, 0), Rvalue::Use(int(1, Ty::U8))),
    );
    match after {
        After::Payload => fb.push(
            throws,
            Stmt::Assign(
                Place {
                    local: r,
                    proj: [Proj::Cast(err_view), Proj::Field(1)].into(),
                },
                Rvalue::Use(int(7, Ty::I64)),
            ),
        ),
        After::Whole => fb.push(
            throws,
            Stmt::Assign(
                Place::local(r),
                Rvalue::Aggregate(res, vec![int(0, Ty::U8), int(0, Ty::I64)]),
            ),
        ),
        _ => {}
    }
    fb.goto(throws, test);
    fb.push(
        returns,
        Stmt::Assign(field(r, 0), Rvalue::Use(int(0, Ty::U8))),
    );
    fb.goto(returns, test);
    fb.assign(test, t, Rvalue::Use(copy_place(field(r, 0))));
    fb.assign(test, c, bin(BinOp::Ne, copy_local(t), int(0, Ty::U8)));
    fb.branch(test, c, err, ok);
    let x = if after == After::TagReadLater {
        let y = fb.local(Ty::I64);
        fb.assign(err, y, Rvalue::Cast(copy_local(t), Ty::I64));
        copy_local(y)
    } else {
        int(1, Ty::I64)
    };
    fb.ret(err, x);
    fb.ret(ok, int(2, Ty::I64));
    let _: AggId = res;
    pb.add(fb.finish());
    (pb.finish(), test.0 as usize)
}

fn jump(p: &Program, b: usize) -> Option<BlockId> {
    match p.funcs[0].blocks[b].term {
        Terminator::Goto(t) => Some(t),
        _ => None,
    }
}

#[test]
fn each_return_goes_where_its_tag_sends_it() {
    for after in [After::Nothing, After::Payload] {
        let (mut p, test) = program(after, false);
        assert!(run(&p.aggs.clone(), &mut p.funcs[0]));
        assert_valid(&p);
        assert_eq!(
            jump(&p, 1),
            Some(BlockId(4)),
            "the throwing return to the error path"
        );
        assert_eq!(jump(&p, 2), Some(BlockId(5)), "the Ok return past the test");
        assert_ne!(jump(&p, 1), Some(BlockId(test as u32)));
    }
}

#[test]
fn an_undecided_tag_stays_tested() {
    for (after, taken) in [
        (After::Whole, false),
        (After::TagReadLater, false),
        (After::Nothing, true),
    ] {
        let (mut p, test) = program(after, taken);
        let aggs = p.aggs.clone();
        run(&aggs, &mut p.funcs[0]);
        assert_eq!(jump(&p, 1), Some(BlockId(test as u32)));
    }
}

/// How the way without an error leaves the error's local ([`in_a_register`]).
#[derive(Clone, Copy, PartialEq)]
enum Left {
    /// `e = 0`.
    None,
    /// `e = 0`, then `e` from the parameter.
    Written,
}

/// A callee's error that comes back in a register: `if (p) { e = q } else { e = 0 }; c = e != 0;
/// branch c, err, ok`, or `c = 0 == e; branch c, ok, err`. `err` returns `e`, `ok` returns 2.
fn in_a_register(name: &str, left: Left, eq: bool, address_taken: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::internal("f", &[Ty::Bool, Ty::U64], Ty::U64);
    let (p, q) = (fb.param(0), fb.param(1));
    let e = fb.local(Ty::U64);
    let (c, a) = (fb.local(Ty::Bool), fb.local(Ty::Ptr));
    let blocks: Vec<BlockId> = (0..6).map(|_| fb.block()).collect();
    let [entry, throws, returns, test, err, ok] = blocks[..] else {
        unreachable!()
    };
    if address_taken {
        fb.assign(entry, a, Rvalue::AddrOf(Place::local(e)));
    }
    fb.branch(entry, p, throws, returns);
    fb.assign(throws, e, Rvalue::Use(copy_local(q)));
    fb.goto(throws, test);
    fb.assign(returns, e, Rvalue::Use(int(0, Ty::U64)));
    if left == Left::Written {
        fb.assign(returns, e, Rvalue::Use(copy_local(q)));
    }
    fb.goto(returns, test);
    match eq {
        true => {
            fb.assign(test, c, bin(BinOp::Eq, int(0, Ty::U64), copy_local(e)));
            fb.branch(test, c, ok, err);
        }
        false => {
            fb.assign(test, c, bin(BinOp::Ne, copy_local(e), int(0, Ty::U64)));
            fb.branch(test, c, err, ok);
        }
    }
    fb.ret(err, copy_local(e));
    fb.ret(ok, int(2, Ty::U64));
    let mut f = fb.finish();
    f.locals[e.0 as usize].set_name(Some(name.into()));
    pb.add(f);
    pb.finish()
}

#[test]
fn an_error_in_a_register_is_its_own_tag() {
    for name in [TAKEN, RETURNED] {
        for eq in [false, true] {
            let mut p = in_a_register(name, Left::None, eq, false);
            let aggs = p.aggs.clone();
            assert!(run(&aggs, &mut p.funcs[0]), "{name} {eq}");
            assert_valid(&p);
            // The error's way keeps its test, and reads the error after it.
            assert_eq!(jump(&p, 1), Some(BlockId(3)), "{name} {eq}");
            assert_eq!(jump(&p, 2), Some(BlockId(5)), "{name} {eq}");
            assert!(!run(&aggs, &mut p.funcs[0]), "it changes for ever");
        }
    }
}

#[test]
fn a_register_that_may_hold_something_else_keeps_its_test() {
    let kept = [
        // Written again after the 0.
        in_a_register(TAKEN, Left::Written, false, false),
        // Something may write to it through its address.
        in_a_register(TAKEN, Left::None, false, true),
        // No error: a loop's counter, say.
        in_a_register("i", Left::None, false, false),
    ];
    for (k, mut p) in kept.into_iter().enumerate() {
        let aggs = p.aggs.clone();
        assert!(!run(&aggs, &mut p.funcs[0]), "{k}");
    }
}

/// A block that sets the error and tests it itself, and jumps to itself, stays as it is.
#[test]
fn a_test_that_jumps_to_itself_ends() {
    let mut p = in_a_register(TAKEN, Left::None, false, false);
    // The way without an error tests again and again.
    let Terminator::Branch { els, .. } = &mut p.funcs[0].blocks[3].term else {
        panic!("the test")
    };
    *els = BlockId(3);
    let aggs = p.aggs.clone();
    let rounds = (0..5).take_while(|_| run(&aggs, &mut p.funcs[0])).count();
    assert!(rounds < 2, "{rounds}");
}
