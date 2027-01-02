//! Unit tests of handing a function's return slot to a call whose result it returns, on
//! hand-built VIR shaped like `return x > 0 ? a : g(x)` with a two-word result.

use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{
    BlockId, Callee, Function, Local, Operand, ParamAttrs, Place, Program, Proj, Rvalue, Stmt,
    Terminator, Ty,
};

fn run(f: &mut Function) -> bool {
    super::run(&[], f)
}

/// What the test changes in [`program`]'s function.
#[derive(Clone, Copy, PartialEq, Debug)]
enum With {
    Nothing,
    /// The function reads its slot.
    SlotRead,
    /// It hands the slot to the call as well.
    SlotPassed,
    /// Its last param may be reached through another pointer.
    SlotShared,
    /// Its last param is only read (a borrowed argument).
    SlotReadonly,
    /// The function returns a number, so its last param is an argument.
    ReturnsNumber,
    /// The temporary has a value before the call.
    TempWritten,
    /// The temporary is read again after the copy.
    TempReadAgain,
    /// The temporary's address is also kept elsewhere.
    TempAddressKept,
    /// Something else is written to the slot before the copy.
    WriteBeforeCopy,
    /// Only a word of the temporary is copied.
    OneWord,
    /// The copy's block is reached another way too.
    OtherPred,
    /// The call is of a pointer to a function.
    ThroughPointer,
}

/// `f(x, g, ret)`: `branch x, call, short`; `short` writes two words to `*ret`; `call` is
/// `r = &tmp; g(x, r) -> join` and `join` is `*ret = tmp; return`.
fn program(with: With) -> (Program, BlockId, BlockId) {
    let mut pb = ProgramBuilder::new();
    let pair = pb.agg("Pair", 16, 8, &[(Ty::U64, 0), (Ty::U64, 8)]);
    let g = pb.reserve();
    let n = with == With::ReturnsNumber;
    let ret_ty = if n { Ty::I64 } else { Ty::Unit };
    let mut fb = FuncBuilder::internal("f", &[Ty::Bool, Ty::Ptr, Ty::Ptr], ret_ty);
    let (x, other, ret) = (fb.param(0), fb.param(1), fb.param(2));
    let (tmp, again) = (fb.local(Ty::Agg(pair)), fb.local(Ty::Agg(pair)));
    let (r, kept, word) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr), fb.local(Ty::U64));
    let [entry, short, call, join] = [(); 4].map(|()| fb.block());
    let slot = |f: Option<u32>| Place {
        local: ret,
        proj: (std::iter::once(Proj::Deref(Ty::Agg(pair))))
            .chain(f.map(Proj::Field))
            .collect(),
    };
    let done = match n {
        true => int(0, Ty::I64),
        false => Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit),
    };
    fb.branch(entry, x, call, short);
    for i in 0..2 {
        fb.push(
            short,
            Stmt::Assign(slot(Some(i)), Rvalue::Use(int(7, Ty::U64))),
        );
    }
    match with {
        With::OtherPred => fb.goto(short, join),
        _ => fb.ret(short, done.clone()),
    }
    if with == With::TempWritten || with == With::OtherPred {
        for i in 0..2 {
            fb.push(
                entry,
                Stmt::Assign(field(tmp, i), Rvalue::Use(int(1, Ty::U64))),
            );
        }
    }
    if with == With::SlotRead {
        fb.assign(call, word, Rvalue::Use(copy_place(slot(Some(0)))));
    }
    if with == With::TempAddressKept {
        fb.assign(call, kept, Rvalue::AddrOf(Place::local(tmp)));
        fb.push(
            call,
            Stmt::Assign(deref(other, Ty::Ptr), Rvalue::Use(copy_local(kept))),
        );
    }
    fb.assign(call, r, Rvalue::AddrOf(Place::local(tmp)));
    let first = if with == With::SlotPassed { ret } else { other };
    fb.term(
        call,
        Terminator::Call {
            callee: match with {
                With::ThroughPointer => {
                    Callee::ptr(copy_local(other), vec![Ty::Ptr, Ty::Ptr], Ty::Unit)
                }
                _ => Callee::Func(g),
            },
            args: vec![copy_local(first), copy_local(r)],
            dest: None,
            next: join,
            unwind: None,
        },
    );
    if with == With::WriteBeforeCopy {
        fb.push(
            join,
            Stmt::Assign(slot(Some(0)), Rvalue::Use(int(9, Ty::U64))),
        );
    }
    match with {
        With::OneWord => fb.push(
            join,
            Stmt::Assign(slot(Some(0)), Rvalue::Use(copy_place(field(tmp, 0)))),
        ),
        _ => fb.push(join, Stmt::Assign(slot(None), Rvalue::Use(copy_local(tmp)))),
    }
    if with == With::TempReadAgain {
        fb.assign(join, again, Rvalue::Use(copy_local(tmp)));
    }
    fb.ret(join, done);
    let mut f = fb.finish();
    let out = ParamAttrs {
        noalias: with != With::SlotShared,
        readonly: with == With::SlotReadonly,
        nonnull: true,
        dereferenceable: 16,
        ..ParamAttrs::default()
    };
    f.param_attrs = vec![ParamAttrs::default(), ParamAttrs::default(), out];
    pb.add(f);
    let mut gb = FuncBuilder::internal("g", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
    let b = gb.block();
    let to = gb.param(1);
    for i in 0..2 {
        let p = Place {
            local: to,
            proj: [Proj::Deref(Ty::Agg(pair)), Proj::Field(i)].into(),
        };
        gb.push(b, Stmt::Assign(p, Rvalue::Use(int(5, Ty::U64))));
    }
    gb.ret(b, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
    pb.set(g, gb.finish());
    let program = pb.finish();
    assert_valid(&program);
    (program, call, join)
}

fn f(p: &mut Program) -> &mut Function {
    (p.funcs.iter_mut().find(|f| f.symbol == "f")).expect("f")
}

/// The last argument of the call that ends `b`.
fn last_arg(f: &Function, b: BlockId) -> Local {
    match &f.blocks[b.0 as usize].term {
        Terminator::Call { args, .. } => match args.last() {
            Some(Operand::Copy(p)) if p.proj.is_empty() => p.local,
            a => panic!("{a:?}"),
        },
        t => panic!("{t:?}"),
    }
}

#[test]
fn a_call_whose_result_is_returned_writes_to_the_return_slot() {
    let (mut p, call, join) = program(With::Nothing);
    assert!(run(f(&mut p)));
    assert_valid(&p);
    let f = f(&mut p);
    assert_eq!(last_arg(f, call), Local(2));
    assert!(f.blocks[call.0 as usize].stmts.is_empty(), "{f:?}");
    assert!(f.blocks[join.0 as usize].stmts.is_empty(), "{f:?}");
    assert!(!run(f), "once is all");
}

#[test]
fn a_slot_or_a_result_something_else_sees_is_left_alone() {
    use With::*;
    for with in [
        SlotRead,
        SlotPassed,
        SlotShared,
        SlotReadonly,
        ReturnsNumber,
        TempWritten,
        TempReadAgain,
        TempAddressKept,
        WriteBeforeCopy,
        OneWord,
        OtherPred,
        ThroughPointer,
    ] {
        let (mut p, call, _) = program(with);
        let before = format!("{:?}", f(&mut p));
        assert!(!run(f(&mut p)), "{with:?}");
        assert_eq!(format!("{:?}", f(&mut p)), before, "{with:?}");
        assert_ne!(last_arg(f(&mut p), call), Local(2), "{with:?}");
    }
}

#[test]
fn a_call_with_an_unwind_edge_keeps_its_temporary() {
    let (mut p, call, join) = program(With::Nothing);
    let f = f(&mut p);
    if let Terminator::Call { unwind, .. } = &mut f.blocks[call.0 as usize].term {
        *unwind = Some(join);
    }
    assert!(!run(f));
}

/// What the block after the call does in [`in_a_result`].
#[derive(Clone, Copy, PartialEq, Debug)]
enum After {
    TagAndValue,
    /// It reads the temporary again.
    ReadAgain,
    /// It copies the value over the tag (a field of the layout itself).
    OverTheTag,
}

/// `f(x, ret)`, whose result has a tag and a value: `r = &tmp; g(x, r) -> join` and `join` stores the tag
/// 0 and `tmp` as the value.
fn in_a_result(after: After) -> (Program, BlockId, BlockId) {
    let mut pb = ProgramBuilder::new();
    let pair = pb.agg("Pair", 16, 8, &[(Ty::U64, 0), (Ty::U64, 8)]);
    let whole = pb.agg("Result<Pair, Error>", 24, 8, &[(Ty::U8, 0)]);
    let fields = [(Ty::U8, 0), (Ty::Agg(pair), 8)];
    let ok = pb.agg("Result<Pair, Error>::Ok", 24, 8, &fields);
    let bare = pb.agg("Bare", 24, 8, &[(Ty::Agg(pair), 0)]);
    let g = pb.reserve();
    let mut fb = FuncBuilder::internal("f", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
    let (x, ret) = (fb.param(0), fb.param(1));
    let (tmp, again) = (fb.local(Ty::Agg(pair)), fb.local(Ty::Agg(pair)));
    let r = fb.local(Ty::Ptr);
    let [call, join] = [(); 2].map(|()| fb.block());
    let slot = |proj: &[Proj]| Place {
        local: ret,
        proj: [&[Proj::Deref(Ty::Agg(whole))], proj].concat().into(),
    };
    let unit = || Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit);
    fb.assign(call, r, Rvalue::AddrOf(Place::local(tmp)));
    fb.term(
        call,
        Terminator::Call {
            callee: Callee::Func(g),
            args: vec![copy_local(x), copy_local(r)],
            dest: None,
            next: join,
            unwind: None,
        },
    );
    let tag = Stmt::Assign(slot(&[Proj::Field(0)]), Rvalue::Use(int(0, Ty::U8)));
    let value = match after {
        After::OverTheTag => slot(&[Proj::Cast(bare), Proj::Field(0)]),
        _ => slot(&[Proj::Cast(ok), Proj::Field(1)]),
    };
    fb.push(join, tag);
    fb.push(join, Stmt::Assign(value, Rvalue::Use(copy_local(tmp))));
    if after == After::ReadAgain {
        fb.assign(join, again, Rvalue::Use(copy_local(tmp)));
    }
    fb.ret(join, unit());
    let mut f = fb.finish();
    let out = ParamAttrs {
        noalias: true,
        nonnull: true,
        dereferenceable: 24,
        ..ParamAttrs::default()
    };
    f.param_attrs = vec![ParamAttrs::default(), out];
    pb.add(f);
    let mut gb = FuncBuilder::internal("g", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
    let b = gb.block();
    gb.ret(b, unit());
    pb.set(g, gb.finish());
    let program = pb.finish();
    assert_valid(&program);
    (program, call, join)
}

#[test]
fn a_call_that_gives_the_value_of_a_result_writes_to_its_place() {
    let (mut p, call, join) = in_a_result(After::TagAndValue);
    assert!(run(f(&mut p)));
    assert_valid(&p);
    let g = f(&mut p);
    assert!(g.blocks[join.0 as usize].stmts.is_empty(), "{g:?}");
    let before = &g.blocks[call.0 as usize].stmts;
    let to_slot = |s: &Stmt| match s {
        Stmt::Assign(_, Rvalue::AddrOf(p)) => p.local == Local(1) && p.proj.len() == 3,
        Stmt::Assign(d, _) => d.local == Local(1),
        _ => false,
    };
    assert!(before.len() == 2 && before.iter().all(to_slot), "{g:?}");
    for after in [After::ReadAgain, After::OverTheTag] {
        let (mut p, ..) = in_a_result(after);
        assert!(!run(f(&mut p)), "{after:?}");
    }
}
