//! Unit tests for functions that give their error back in a register.

use velt_vir::vir::FuncId;

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;

const ERROR: &str = "Result<void, std/prelude/errors::Error>";

/// What a test varies.
#[derive(Clone, Copy)]
struct Case {
    /// The name of the result's aggregate.
    result: &'static str,
    /// Of `check`.
    inline: Inline,
    linkage: Linkage,
    /// `main` holds `check`'s address.
    pointed: bool,
    /// `main` reads the slot once more, whole.
    whole: bool,
}

const PLAIN: Case = Case {
    result: ERROR,
    inline: Inline::Default,
    linkage: Linkage::Internal,
    pointed: false,
    whole: false,
};

/// `check(x, out)` throws the "object" at `x * 8` for `x >= 100`; `hand(x, out)` calls it and hands
/// its error on; `main(x)` calls `hand` in a loop with `x`, `x + 1`, … and gives the first error,
/// or how many calls threw none (three at most).
fn program(case: Case) -> Program {
    let mut pb = ProgramBuilder::new();
    let result = pb.agg(case.result, 16, 8, &[(Ty::U8, 0)]);
    let error = pb.agg("the error", 16, 8, &[(Ty::U8, 0), (Ty::Ptr, 8)]);
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let tag = |at: Local| {
        let mut p = deref(at, Ty::Agg(result));
        p.proj.push(Proj::Field(0));
        p
    };
    let thrown = |mut p: Place| {
        p.proj.extend([Proj::Cast(error), Proj::Field(1)]);
        p
    };
    let set = |fb: &mut FuncBuilder, b: BlockId, out: Local, e: Option<Operand>| {
        let failed = int(i128::from(e.is_some()), Ty::U8);
        fb.push(b, Stmt::Assign(tag(out), Rvalue::Use(failed)));
        if let Some(e) = e {
            let to = thrown(deref(out, Ty::Agg(result)));
            fb.push(b, Stmt::Assign(to, Rvalue::Use(e)));
        }
        fb.ret(b, unit());
    };
    let named = |fb: FuncBuilder| {
        let mut f = fb.finish();
        f.locals[1].set_name(Some(OUT.into()));
        f
    };

    let mut fb = FuncBuilder::new("check", &[Ty::I64, Ty::Ptr], Ty::Unit, case.linkage);
    let (x, out) = (fb.param(0), fb.param(1));
    let (large, at, e) = (fb.local(Ty::Bool), fb.local(Ty::I64), fb.local(Ty::Ptr));
    let (b, bad, good) = (fb.block(), fb.block(), fb.block());
    fb.assign(b, large, bin(BinOp::Ge, copy_local(x), int(100, Ty::I64)));
    fb.branch(b, large, bad, good);
    fb.assign(bad, at, bin(BinOp::Mul, copy_local(x), int(8, Ty::I64)));
    fb.assign(bad, e, Rvalue::Cast(copy_local(at), Ty::Ptr));
    set(&mut fb, bad, out, Some(copy_local(e)));
    set(&mut fb, good, out, None);
    let mut check = named(fb);
    check.inline = case.inline;
    let check = pb.add(check);

    // A call of `f(x, &r)`, and the blocks for an error and for none.
    let call = |fb: &mut FuncBuilder, b: BlockId, f: FuncId, x: Local| {
        let (r, at) = (fb.local(Ty::Agg(result)), fb.local(Ty::Ptr));
        let (t, failed) = (fb.local(Ty::U8), fb.local(Ty::Bool));
        fb.assign(b, at, Rvalue::AddrOf(Place::local(r)));
        let args = vec![copy_local(x), copy_local(at)];
        let b = fb.call(b, Callee::Func(f), args, None);
        fb.assign(b, t, Rvalue::Use(copy_place(field(r, 0))));
        fb.assign(b, failed, bin(BinOp::Ne, copy_local(t), int(0, Ty::U8)));
        let (bad, good) = (fb.block(), fb.block());
        fb.branch(b, failed, bad, good);
        (r, bad, good)
    };
    let mut fb = FuncBuilder::new("hand", &[Ty::I64, Ty::Ptr], Ty::Unit, Linkage::Internal);
    let (x, out) = (fb.param(0), fb.param(1));
    let b = fb.block();
    let (r, bad, good) = call(&mut fb, b, check, x);
    set(&mut fb, bad, out, Some(copy_place(thrown(Place::local(r)))));
    set(&mut fb, good, out, None);
    let hand = pb.add(named(fb));

    let mut fb = FuncBuilder::export("main", &[Ty::I64], Ty::I64);
    let x = fb.param(0);
    let (n, more, e, given) = (
        fb.local(Ty::I64),
        fb.local(Ty::Bool),
        fb.local(Ty::Ptr),
        fb.local(Ty::I64),
    );
    let (entry, head, done) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, n, Rvalue::Use(int(0, Ty::I64)));
    if case.pointed {
        let f = fb.local(Ty::Ptr);
        fb.assign(
            entry,
            f,
            Rvalue::Use(Operand::Const(Const::Func(check), Ty::Ptr)),
        );
    }
    fb.goto(entry, head);
    let body = fb.block();
    fb.assign(head, more, bin(BinOp::Lt, copy_local(n), int(3, Ty::I64)));
    fb.branch(head, more, body, done);
    let (r, bad, good) = call(&mut fb, body, hand, x);
    if case.whole {
        let copy = fb.local(Ty::Agg(result));
        fb.assign(good, copy, Rvalue::Use(copy_local(r)));
    }
    fb.assign(good, n, bin(BinOp::Add, copy_local(n), int(1, Ty::I64)));
    fb.assign(good, x, bin(BinOp::Add, copy_local(x), int(1, Ty::I64)));
    fb.goto(good, head);
    fb.assign(bad, e, Rvalue::Use(copy_place(thrown(Place::local(r)))));
    fb.assign(bad, given, Rvalue::Cast(copy_local(e), Ty::I64));
    fb.ret(bad, copy_local(given));
    fb.ret(done, copy_local(n));
    pb.add(fb.finish());
    pb.finish()
}

fn func<'p>(p: &'p Program, name: &str) -> &'p Function {
    p.funcs.iter().find(|f| f.symbol == name).unwrap()
}

/// `main`'s results: none thrown, thrown by the third call, by the first.
fn results(p: &Program) -> Vec<u64> {
    [0, 98, 500]
        .map(|x| {
            Interp::new(p, RecordingHost::default())
                .call_symbol("main", &[x])
                .unwrap()
        })
        .to_vec()
}

/// The pass over `case`'s program, which goes on giving the same.
fn after(case: Case) -> Program {
    let mut p = program(case);
    assert_eq!(results(&p), [3, 800, 4000]);
    run(&mut p);
    assert_valid(&p);
    assert_eq!(results(&p), [3, 800, 4000], "{p}");
    p
}

fn addresses(f: &Function) -> usize {
    (f.blocks.iter().flat_map(|b| &b.stmts))
        .filter(|s| matches!(s, Stmt::Assign(_, Rvalue::AddrOf(_))))
        .count()
}

#[test]
fn an_error_comes_back_in_a_register_and_no_slot_is_left() {
    let p = after(PLAIN);
    for name in ["check", "hand"] {
        let f = func(&p, name);
        assert_eq!((&f.params[..], f.ret), (&[Ty::I64][..], Ty::U64), "{p}");
    }
    assert_eq!(addresses(func(&p, "main")) + addresses(func(&p, "hand")), 0);
    // `hand` returns what `check` gave it.
    let tests = |f: &Function| {
        let branch = |b: &&BasicBlock| matches!(b.term, Terminator::Branch { .. });
        f.blocks.iter().filter(branch).count()
    };
    assert_eq!(tests(func(&p, "hand")), 0, "{p}");
}

/// A function whose callers aren't all known, or whose code may come from another build, keeps its
/// slot; `hand`, which calls it, does not.
#[test]
fn a_function_others_call_keeps_its_slot() {
    for case in [
        Case {
            pointed: true,
            ..PLAIN
        },
        Case {
            inline: Inline::Never,
            ..PLAIN
        },
        Case {
            linkage: Linkage::Export,
            ..PLAIN
        },
    ] {
        let p = after(case);
        assert_eq!(func(&p, "check").params, [Ty::I64, Ty::Ptr], "{p}");
        assert_eq!(func(&p, "hand").params, [Ty::I64], "{p}");
    }
}

/// An error that may itself be null can't say "none" by it.
#[test]
fn an_error_that_may_be_null_keeps_the_slot() {
    for result in [
        "Result<void, OptionU<main::Mine>>",
        "Result<void, Option<main::Mine>>",
        "Result<void, Ptr<u8>>",
        "Result<void, main::Mine | null>",
        "Mine<void, main::Mine>",
    ] {
        let p = after(Case { result, ..PLAIN });
        assert_eq!(func(&p, "check").ret, Ty::Unit, "{result}");
    }
}

/// A slot that is read in another way than for its tag and its error is still written.
#[test]
fn a_slot_used_for_more_is_written() {
    let p = after(Case {
        whole: true,
        ..PLAIN
    });
    assert_eq!(func(&p, "hand").ret, Ty::U64);
    assert_eq!(addresses(func(&p, "main")), 1);
}

/// What a function does with a local that held the test of an error, once that is written again,
/// says nothing of the error: `failed = e != 0; failed = x; if (failed) return e; return 0`.
#[test]
fn a_test_written_again_is_no_test_of_the_error() {
    for again in [false, true] {
        let mut fb = FuncBuilder::new("hand", &[Ty::U64, Ty::Bool], Ty::U64, Linkage::Internal);
        let (e, x) = (fb.param(0), fb.param(1));
        let (failed, error) = (fb.local(Ty::Bool), fb.local(Ty::U64));
        let (b, bad, good) = (fb.block(), fb.block(), fb.block());
        fb.push(b, test(failed, e));
        if again {
            fb.assign(b, failed, Rvalue::Use(copy_local(x)));
        }
        fb.branch(b, failed, bad, good);
        fb.assign(bad, error, Rvalue::Use(copy_local(e)));
        fb.ret(bad, copy_local(error));
        fb.assign(good, error, Rvalue::Use(NONE));
        fb.ret(good, copy_local(error));
        let mut f = fb.finish();
        hand_on(&mut f);
        let tests = matches!(f.blocks[0].term, Terminator::Branch { .. });
        assert_eq!(tests, again);
    }
}

/// The same for a slot's tag: `tag = r.tag; tag = 1; if (tag != 0)` asks nothing of the error.
#[test]
fn a_tag_written_again_is_no_tag() {
    let mut fb = FuncBuilder::export("main", &[], Ty::Bool);
    let (r, t, failed) = (fb.local(Ty::U64), fb.local(Ty::U8), fb.local(Ty::Bool));
    let (e, tested) = (fb.local(Ty::U64), fb.local(Ty::Bool));
    let b = fb.block();
    fb.assign(b, t, Rvalue::Use(copy_place(field(r, 0))));
    fb.assign(b, t, Rvalue::Use(int(1, Ty::U8)));
    fb.assign(b, failed, bin(BinOp::Ne, copy_local(t), int(0, Ty::U8)));
    fb.ret(b, copy_local(failed));
    let mut f = fb.finish();
    let asks = f.blocks[0].stmts[2].clone();
    read_errors(&mut f, &FxHashMap::from_iter([(r, (e, tested))]));
    assert!(f.blocks[0].stmts.contains(&asks), "{:#?}", f.blocks[0]);
}
