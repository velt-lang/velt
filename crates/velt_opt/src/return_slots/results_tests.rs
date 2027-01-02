//! Unit tests of handing a function's return slot to a call that may throw, on hand-built VIR shaped like
//! `return g(x)` where both give a `Result`: the tag tested, and each way copied.

use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{
    AggId, BinOp, BlockId, Callee, Const, Function, Local, Operand, ParamAttrs, Place, Program,
    Proj, Rvalue, Stmt, Terminator, Ty,
};

/// What the test changes in [`program`]'s function.
#[derive(Clone, Copy, PartialEq, Debug)]
enum With {
    Nothing,
    /// The value is copied field by field into locals and built again.
    Rebuilt,
    /// ... with its two fields the other way round.
    RebuiltTurned,
    /// The error's way calls a function first (the place of a throw).
    CallOnTheErrorsWay,
    /// The value's way calls a function first (a drop, a `finally`).
    CallOnTheValuesWay,
    /// The error is caught: its way returns a value of its own.
    Caught,
    /// An argument of the call points into the slot (`x = g(x)`).
    SlotPassed,
    /// The value's way stores another value.
    OtherValue,
    /// ... or the tag of an error.
    WrongTag,
    /// The value's way hands the slot to another function.
    SlotPassedLater,
    /// The slot has a value before the call.
    SlotWrittenBefore,
    /// A way without the call ends in the block that stores the tag, after a value of its own.
    OtherWay,
    /// The value's way stores no value (`Result<void, E>`).
    NoValue,
    /// The call is in a loop.
    Loop,
    /// The type is an enum of the program's, whose tag may be more than 0 or 1.
    OtherEnum,
    /// The tag is written on the ways without a test.
    NoTest,
}

struct Made {
    program: Program,
    call: BlockId,
    ways: [BlockId; 2],
}

/// `f(x, ret)`: `r = &tmp; g(x, r) -> test`; `test` branches on `tmp.0 != 0` to `err` and `ok`, each of
/// which writes the tag and copies its payload to `*ret`.
fn program(with: With) -> Made {
    let mut pb = ProgramBuilder::new();
    let pair = pb.agg("Pair", 16, 8, &[(Ty::U64, 0), (Ty::U64, 8)]);
    let name = match with {
        With::OtherEnum => "Shape",
        _ => "Result<Pair, Error>",
    };
    let whole = pb.agg(name, 24, 8, &[(Ty::U8, 0)]);
    let ok_view = pb.agg(
        "Result<Pair, Error>::Ok",
        24,
        8,
        &[(Ty::U8, 0), (Ty::Agg(pair), 8)],
    );
    let err_view = pb.agg(
        "Result<Pair, Error>::Err",
        24,
        8,
        &[(Ty::U8, 0), (Ty::Ptr, 8)],
    );
    let (g, note) = (pb.reserve(), pb.reserve());
    let mut fb = FuncBuilder::internal("f", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
    let (x, ret) = (fb.param(0), fb.param(1));
    let tmp = fb.local(Ty::Agg(whole));
    let (r, tag, bad) = (fb.local(Ty::Ptr), fb.local(Ty::U8), fb.local(Ty::Bool));
    let (a, b) = (fb.local(Ty::U64), fb.local(Ty::U64));
    let skip = fb.local(Ty::Bool);
    let [entry, call, test, err, noted, dropped, ok, end] = [(); 8].map(|()| fb.block());
    let slot = |proj: &[Proj]| Place {
        local: ret,
        proj: [&[Proj::Deref(Ty::Agg(whole))], proj].concat().into(),
    };
    let given = |proj: &[Proj]| Place {
        local: tmp,
        proj: proj.into(),
    };
    let payload = |v: AggId| vec![Proj::Cast(v), Proj::Field(1)];
    let word = |v: AggId, i: u32| [payload(v), vec![Proj::Field(i)]].concat();
    if with == With::SlotWrittenBefore {
        fb.push(
            entry,
            Stmt::Assign(slot(&[Proj::Field(0)]), Rvalue::Use(int(0, Ty::U8))),
        );
    }
    let tagged = |k| Stmt::Assign(slot(&[Proj::Field(0)]), Rvalue::Use(int(k, Ty::U8)));
    if with == With::OtherWay {
        fb.assign(entry, a, Rvalue::Use(int(0, Ty::U64)));
        fb.assign(entry, skip, bin(BinOp::Eq, copy_local(a), int(0, Ty::U64)));
        fb.branch(entry, skip, end, call);
    } else {
        fb.goto(entry, call);
    }
    fb.assign(call, r, Rvalue::AddrOf(Place::local(tmp)));
    let to = |f, args, next| Terminator::Call {
        callee: Callee::Func(f),
        args,
        dest: None,
        next,
        unwind: None,
    };
    let first = if with == With::SlotPassed { ret } else { x };
    fb.term(call, to(g, vec![copy_local(first), copy_local(r)], test));
    fb.assign(test, tag, Rvalue::Use(copy_place(given(&[Proj::Field(0)]))));
    fb.assign(
        test,
        bad,
        Rvalue::Binary(BinOp::Ne, copy_local(tag), int(0, Ty::U8)),
    );
    let bad_way = match with {
        With::CallOnTheErrorsWay => err,
        _ => noted,
    };
    let good_way = match with {
        With::CallOnTheValuesWay => dropped,
        _ => ok,
    };
    match with {
        With::NoTest => fb.branch(test, bad, ok, ok),
        _ => fb.branch(test, bad, bad_way, good_way),
    }
    fb.term(err, to(note, vec![copy_local(x)], noted));
    fb.term(dropped, to(note, vec![copy_local(x)], ok));
    if with == With::Caught {
        let own = Rvalue::Aggregate(pair, vec![int(3, Ty::U64), int(4, Ty::U64)]);
        fb.push(noted, tagged(0));
        fb.push(noted, Stmt::Assign(slot(&payload(ok_view)), own));
    } else {
        let error = Rvalue::Use(copy_place(given(&payload(err_view))));
        fb.push(noted, tagged(1));
        fb.push(noted, Stmt::Assign(slot(&payload(err_view)), error));
    }
    fb.ret(noted, Operand::Const(Const::Unit, Ty::Unit));
    if matches!(with, With::Rebuilt | With::RebuiltTurned) {
        fb.assign(ok, a, Rvalue::Use(copy_place(given(&word(ok_view, 0)))));
        fb.assign(ok, b, Rvalue::Use(copy_place(given(&word(ok_view, 1)))));
    }
    let tag_at = if with == With::OtherWay { end } else { ok };
    fb.push(tag_at, tagged(i128::from(with == With::WrongTag)));
    let value = match with {
        With::Rebuilt => Rvalue::Aggregate(pair, vec![copy_local(a), copy_local(b)]),
        With::RebuiltTurned => Rvalue::Aggregate(pair, vec![copy_local(b), copy_local(a)]),
        With::OtherValue => Rvalue::Aggregate(pair, vec![int(1, Ty::U64), int(2, Ty::U64)]),
        _ => Rvalue::Use(copy_place(given(&payload(ok_view)))),
    };
    if with != With::NoValue {
        fb.push(ok, Stmt::Assign(slot(&payload(ok_view)), value));
    }
    match with {
        With::Loop => fb.goto(ok, call),
        With::SlotPassedLater => fb.term(ok, to(note, vec![copy_local(ret)], end)),
        With::OtherWay => fb.goto(ok, end),
        _ => fb.ret(ok, Operand::Const(Const::Unit, Ty::Unit)),
    }
    fb.ret(end, Operand::Const(Const::Unit, Ty::Unit));
    let mut f = fb.finish();
    f.param_attrs = vec![
        ParamAttrs::default(),
        ParamAttrs {
            noalias: true,
            nonnull: true,
            dereferenceable: 24,
            ..ParamAttrs::default()
        },
    ];
    pb.add(f);
    for (id, name, params) in [(g, "g", 2), (note, "note", 1)] {
        let mut b = FuncBuilder::internal(name, &vec![Ty::Ptr; params], Ty::Unit);
        let only = b.block();
        b.ret(only, Operand::Const(Const::Unit, Ty::Unit));
        pb.set(id, b.finish());
    }
    let program = pb.finish();
    assert_valid(&program);
    Made {
        program,
        call,
        ways: [noted, ok],
    }
}

fn run(p: &mut Program) -> bool {
    let i = p.funcs.iter().position(|f| f.symbol == "f").expect("f");
    super::super::run(&p.aggs, &mut p.funcs[i])
}

fn f(p: &Program) -> &Function {
    p.funcs.iter().find(|f| f.symbol == "f").expect("f")
}

fn last_arg(f: &Function, b: BlockId) -> Option<Local> {
    match &f.blocks[b.0 as usize].term {
        Terminator::Call { args, .. } => match args.last() {
            Some(Operand::Copy(p)) if p.proj.is_empty() => Some(p.local),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn a_call_whose_error_is_only_passed_on_writes_to_the_return_slot() {
    use With::*;
    for with in [Nothing, Rebuilt, CallOnTheErrorsWay, CallOnTheValuesWay] {
        let mut m = program(with);
        assert!(run(&mut m.program), "{with:?}");
        assert_valid(&m.program);
        let f = f(&m.program);
        assert_eq!(last_arg(f, m.call), Some(Local(1)), "{with:?}");
        for way in m.ways {
            let left = f.blocks[way.0 as usize].stmts.iter();
            let writes = |s: &&Stmt| matches!(s, Stmt::Assign(d, _) if d.local == Local(1));
            assert_eq!(left.filter(writes).count(), 0, "{with:?}: {f:?}");
        }
        assert!(!run(&mut m.program), "{with:?}: once is all");
    }
}

/// With nothing left on either way, the test goes; a call on one of them keeps it.
#[test]
fn two_ways_that_only_return_are_one() {
    use With::*;
    for (with, joined) in [
        (Nothing, true),
        (CallOnTheErrorsWay, false),
        (CallOnTheValuesWay, false),
    ] {
        let mut m = program(with);
        assert!(run(&mut m.program));
        let i = m.program.funcs.iter().position(|f| f.symbol == "f");
        let f = &mut m.program.funcs[i.expect("f")];
        assert_eq!(super::join_returns(f), joined, "{with:?}");
        assert_valid(&m.program);
    }
}

#[test]
fn a_result_that_is_changed_on_the_way_is_copied() {
    use With::*;
    for with in [
        Caught,
        SlotPassed,
        RebuiltTurned,
        OtherValue,
        WrongTag,
        SlotPassedLater,
        SlotWrittenBefore,
        OtherWay,
        NoValue,
        Loop,
        OtherEnum,
        NoTest,
    ] {
        let mut m = program(with);
        let before = format!("{:?}", f(&m.program));
        assert!(!run(&mut m.program), "{with:?}");
        assert_eq!(format!("{:?}", f(&m.program)), before, "{with:?}");
    }
}
