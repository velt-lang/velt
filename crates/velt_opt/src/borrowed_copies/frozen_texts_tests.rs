//! Unit tests for the copies of `frozen` params' texts, on hand-built VIR: `f(r)` copies the
//! string in `*r`, something happens, the copy is handed on and dropped.

use super::*;
use crate::str_hooks::StrHook;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BlockId, Const, FuncId, ParamAttrs, Program};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Case {
    /// The copy handed to a function that borrows it, an unknown call before and after.
    Lent,
    /// The same, `r` without `frozen`.
    NotFrozen,
    /// The same, the source outside the bytes `r` promises.
    PastTheEnd,
    /// The same, `r` assigned on the way.
    Reassigned,
    /// The copy handed to a function whose param is only `readonly`.
    LentToReader,
    /// The copy handed to a function that promises nothing (it may take it over).
    TakenOver,
    /// The copy stored in the object of another param.
    Stored,
    /// The copy, or a string another function makes.
    Made,
    /// The same, made in a local of its own and moved.
    MadeApart,
    /// The same, that local also handed to a call that may keep it.
    MadeApartKept,
    /// The same as `Made`, in a loop.
    MadeInLoop,
    /// The same, both one after the other.
    MadeAfter,
    /// The same, made by a function whose slot isn't known to be a result.
    MadeByWriter,
    /// The copy, or a static string's words.
    Static,
}

struct Fns {
    clone: velt_vir::vir::ExternId,
    drop: velt_vir::vir::ExternId,
    other: velt_vir::vir::ExternId,
    borrows: FuncId,
    reads: FuncId,
    nothing: FuncId,
    makes: FuncId,
}

fn attrs(readonly: bool, frozen: bool, noalias: bool) -> ParamAttrs {
    ParamAttrs {
        readonly,
        frozen,
        noalias,
        nonnull: true,
        dereferenceable: 24,
    }
}

fn program(case: Case) -> Program {
    let mut pb = ProgramBuilder::new();
    let obj = pb.agg("Row object", 32, 8, &[(Ty::U64, 0), (Ty::Agg(STR_AGG), 8)]);
    let clone = pb.ext("velt_hook_str_clone", &[Ty::Ptr, Ty::Ptr], Ty::Unit, false);
    let drop = pb.ext("velt_hook_str_drop", &[Ty::Ptr], Ty::Unit, false);
    let other = pb.ext("velt_test_store", &[Ty::Ptr], Ty::Unit, false);
    let mut callee = |name: &str, a: ParamAttrs| {
        let mut fb = FuncBuilder::internal(name, &[Ty::Ptr], Ty::Unit);
        let b = fb.block();
        // Not a function known to only read: it calls one that may do anything.
        let after = fb.call(
            b,
            Callee::Extern(other),
            vec![copy_local(fb.param(0))],
            None,
        );
        fb.ret(after, Operand::Const(Const::Unit, Ty::Unit));
        let mut f = fb.finish();
        f.param_attrs = vec![a];
        pb.add(f)
    };
    let fns = Fns {
        clone,
        drop,
        other,
        borrows: callee("borrows", attrs(true, true, false)),
        reads: callee("reads", attrs(true, false, false)),
        nothing: callee("nothing", attrs(false, false, false)),
        makes: callee("makes", attrs(false, false, true)),
    };
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
    body(&mut fb, &fns, obj, case);
    let mut f = fb.finish();
    let bytes = if case == Case::PastTheEnd { 24 } else { 32 };
    f.param_attrs = vec![
        ParamAttrs {
            dereferenceable: bytes,
            ..attrs(true, case != Case::NotFrozen, false)
        },
        ParamAttrs::default(),
    ];
    pb.add(f);
    pb.finish()
}

fn body(fb: &mut FuncBuilder, fns: &Fns, obj: velt_vir::vir::AggId, case: Case) {
    let (r, out) = (fb.param(0), fb.param(1));
    let field = |p: Local, n| Place {
        local: p,
        proj: [Proj::Deref(Ty::Agg(obj)), Proj::Field(n)].into(),
    };
    let entry = fb.block();
    let (s, m, t) = (
        fb.local(Ty::Ptr),
        fb.local(Ty::Agg(STR_AGG)),
        fb.local(Ty::Ptr),
    );
    if case == Case::Reassigned {
        fb.assign(entry, r, Rvalue::Use(copy_local(out)));
    }
    fb.assign(entry, s, Rvalue::AddrOf(field(r, 1)));
    fb.assign(entry, t, Rvalue::AddrOf(Place::local(m)));
    let copies = |fb: &mut FuncBuilder, b| {
        let args = vec![copy_local(s), copy_local(t)];
        fb.call(b, Callee::Extern(fns.clone), args, None)
    };
    let calls = |fb: &mut FuncBuilder, b, f| fb.call(b, Callee::Func(f), vec![copy_local(t)], None);
    let unknown = |fb: &mut FuncBuilder, b| {
        fb.call(b, Callee::Extern(fns.other), vec![copy_local(out)], None)
    };
    let flag = |fb: &mut FuncBuilder, b| {
        let c = fb.local(Ty::Bool);
        let v = Operand::Copy(field(r, 0));
        fb.assign(b, c, bin(BinOp::Gt, v, int(0, Ty::U64)));
        c
    };
    let mut b = entry;
    match case {
        Case::Made
        | Case::MadeApart
        | Case::MadeApartKept
        | Case::MadeInLoop
        | Case::MadeByWriter => {
            if case == Case::MadeInLoop {
                b = fb.block();
                fb.goto(entry, b);
            }
            let c = flag(fb, b);
            let (yes, no, join) = (fb.block(), fb.block(), fb.block());
            fb.branch(b, c, yes, no);
            let after = copies(fb, yes);
            fb.goto(after, join);
            let by = if case == Case::MadeByWriter {
                fns.nothing
            } else {
                fns.makes
            };
            let after = if matches!(case, Case::MadeApart | Case::MadeApartKept) {
                let (made, slot) = (fb.local(Ty::Agg(STR_AGG)), fb.local(Ty::Ptr));
                fb.assign(no, slot, Rvalue::AddrOf(Place::local(made)));
                let after = fb.call(no, Callee::Func(by), vec![copy_local(slot)], None);
                fb.assign(after, m, Rvalue::Use(copy_local(made)));
                if case == Case::MadeApartKept {
                    let args = vec![copy_local(slot)];
                    fb.call(after, Callee::Extern(fns.other), args, None)
                } else {
                    after
                }
            } else {
                calls(fb, no, by)
            };
            fb.goto(after, join);
            b = join;
        }
        Case::MadeAfter => {
            b = calls(fb, b, fns.makes);
            b = fb.call(b, Callee::Extern(fns.drop), vec![copy_local(t)], None);
            b = copies(fb, b);
        }
        Case::Static => {
            let c = flag(fb, b);
            let words: Vec<Local> = (0..3).map(|_| fb.local(Ty::U64)).collect();
            let m2 = fb.local(Ty::Agg(STR_AGG));
            let (yes, no, join) = (fb.block(), fb.block(), fb.block());
            let copied = copies(fb, b);
            fb.branch(copied, c, yes, no);
            for (k, w) in words.iter().enumerate() {
                let of = Place {
                    local: m,
                    proj: [Proj::Field(k as u32)].into(),
                };
                fb.assign(yes, *w, Rvalue::Use(Operand::Copy(of)));
                fb.assign(no, *w, Rvalue::Use(int(0, Ty::U64)));
            }
            // The other string of the two is dropped where it isn't the one taken.
            let after = fb.call(no, Callee::Extern(fns.drop), vec![copy_local(t)], None);
            fb.goto(yes, join);
            fb.goto(after, join);
            let ops = words.iter().map(|w| copy_local(*w)).collect();
            fb.assign(join, m2, Rvalue::Aggregate(STR_AGG, ops));
            let t2 = fb.local(Ty::Ptr);
            fb.assign(join, t2, Rvalue::AddrOf(Place::local(m2)));
            let after = fb.call(join, Callee::Func(fns.borrows), vec![copy_local(t2)], None);
            let done = fb.call(after, Callee::Extern(fns.drop), vec![copy_local(t2)], None);
            fb.ret(done, Operand::Const(Const::Unit, Ty::Unit));
            return;
        }
        _ => b = copies(fb, b),
    }
    b = unknown(fb, b);
    match case {
        Case::LentToReader => b = calls(fb, b, fns.reads),
        Case::TakenOver => b = calls(fb, b, fns.nothing),
        Case::Stored => fb.push(b, Stmt::Assign(field(out, 1), Rvalue::Use(copy_local(m)))),
        _ => b = calls(fb, b, fns.borrows),
    }
    b = unknown(fb, b);
    b = fb.call(b, Callee::Extern(fns.drop), vec![copy_local(t)], None);
    if case == Case::MadeInLoop {
        let c = flag(fb, b);
        let end: BlockId = fb.block();
        fb.branch(b, c, BlockId(1), end);
        b = end;
    }
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
}

/// The clone and drop calls of `f` once the inliner's run went over it.
fn left(case: Case) -> (usize, usize) {
    let mut p = program(case);
    let rt = Runtime::for_frozen(&p);
    let aggs = p.aggs.clone();
    let f = p.funcs.last_mut().expect("f");
    run_frozen(&aggs, &rt, f);
    let calls = |hook: &StrHook| {
        (f.blocks.iter())
            .filter(|b| matches!(&b.term, Terminator::Call { callee, .. } if hook.matches(callee)))
            .count()
    };
    let n = (calls(&rt.clone), calls(&rt.drop));
    assert_valid(&p);
    n
}

#[test]
fn a_text_of_a_frozen_param_is_borrowed_across_any_call() {
    assert_eq!(left(Case::Lent), (0, 0));
}

#[test]
fn only_the_own_bytes_of_an_unassigned_frozen_param_are_known() {
    assert_eq!(left(Case::NotFrozen), (1, 1));
    assert_eq!(left(Case::PastTheEnd), (1, 1));
    assert_eq!(left(Case::Reassigned), (1, 1));
}

#[test]
fn a_copy_that_may_be_kept_or_taken_over_is_counted() {
    assert_eq!(left(Case::LentToReader), (1, 1));
    assert_eq!(left(Case::TakenOver), (1, 1));
    assert_eq!(left(Case::Stored), (1, 1));
}

#[test]
fn a_string_a_call_makes_keeps_its_drop() {
    assert_eq!(left(Case::Made), (0, 1));
    assert_eq!(left(Case::MadeApart), (0, 1));
    assert_eq!(left(Case::MadeApartKept), (1, 1));
    assert_eq!(left(Case::MadeByWriter), (1, 1));
}

#[test]
fn one_flag_never_stands_for_two_strings() {
    assert_eq!(left(Case::MadeInLoop), (1, 1));
    assert_eq!(left(Case::MadeAfter), (1, 2));
}

#[test]
fn a_static_string_may_join() {
    assert_eq!(left(Case::Static), (0, 0));
}
