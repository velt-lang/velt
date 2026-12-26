//! Unit tests for `char_cursor` on hand-built VIR. Here `charCodeAtWide(p, i)` answers 0, and
//! `charCodeAtFrom(p, i, at, pos)` answers 1 when it could step (a position, and `i` is `at` or
//! the unit after it) and 0 otherwise, with `i` as the position: a loop over `0..n` that sums its
//! reads sums `n - 1` when they step from the last one (reset in front of the loop) and 0 when
//! they don't. Both as Velt functions and as the object's entry points (`TestHost`).

use super::*;
use crate::interp::{Host, Interp, Memory, Trap};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{AggId, ExternFn, Linkage, Program};

const STR: AggId = AggId(0);

/// What the loop does besides reading the string.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Extra {
    Nothing,
    /// The string is a parameter rather than a local.
    Param,
    /// `l.1 = i`: the loop assigns part of the string's local.
    AssignField,
    /// `l = s2`: the loop assigns the whole local.
    AssignWhole,
    /// `velt_hook_str_push_byte(&l, 1)`: an extern that may change it gets it.
    PassToExtern,
    /// `strClone(&l, &t)`: the clone only reads it.
    CloneFrom,
    /// `touch()`: a Velt function, which may assign a borrowed string's holder (a parameter).
    CallFunc,
    /// `*q = s2` through another pointer: a store of a string (a parameter's holder may be it).
    StoreString,
    /// A read in front of the loop too.
    NoLoop,
    /// Two reads in the loop, each stepping from its own last one.
    TwoCalls,
    /// The loop runs twice, inside another loop: it starts over each time.
    Nested,
    /// The string is in memory at a pointer the loop computes each step (`ptradd q, 0`).
    MovingPointer,
    /// The string is the second field of a local (`o.1`, a `string | null`'s), its pointer
    /// assigned `&o.1` again in each step, as lowering does.
    FieldOfLocal,
    /// As `FieldOfLocal`, with its pointer assigned the same address in front of the loop too, as in
    /// a copy of the loop.
    FieldOfLocalTwice,
    /// As `FieldOfLocal`, and the loop writes the local's first field (`o.0 = 0`).
    FieldOfLocalWritten,
    /// The local's address is stored in memory (`*pe = &l`, as a closure's environment holds
    /// it), and the loop stores a string through the pointer it loads back (`*(*pe) = s2`).
    Escapes,
    /// The address copied into a local whose address is taken (`q = &l`, `pq = &q`), loaded
    /// back through that (`*(*pq) = s2`).
    EscapesTaken,
    /// The address in an aggregate (`env = { &l }`), loaded back from its field.
    EscapesAggregate,
    /// The address handed to a call that returns a pointer (`back = id(&l)`).
    EscapesCall,
    /// The address handed to a call through a function pointer, which stores it
    /// (`(stash)(&l, &e)`), loaded back from where it went.
    EscapesIndirect,
    /// The string a parameter, and `strAppend(&t, p)`: the loop appends it to a local of its own.
    AppendFrom,
    /// The string a parameter, and `strConcat(p, p, &t)`.
    ConcatFrom,
    /// The string a parameter, and `strConcat(&t, &t, p)`: the loop writes the string.
    ConcatInto,
    /// The string a parameter, and `sliceWide(p, 0, 1, &t)` (prebuilt).
    SliceFrom,
    /// The pointer to the local's string assigned twice, and `sliceWide(p, 0, 1, &l)`: the slice
    /// replaces the string.
    SliceIntoBase,
    /// The string a parameter, and a builder's `strbufNew(16, &t)`.
    BuilderFrom,
    /// The string a parameter, and a builder's `strPushText(&t, p)`, which gets the string's
    /// pointer.
    BuilderGets,
    /// The string a parameter, and `strAppend(p, &t)`: the loop appends to the string itself.
    AppendTo,
    /// The pointer to the local's string assigned twice (memory whose bases are `l`), and
    /// `strAppend(&t, p)`.
    AppendFromBase,
    /// As `AppendFromBase`, with `strAppend(&l, p)` through another pointer to the local.
    AppendToBase,
}

/// Where the translation is: the program's Velt functions, or the object's entry points.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    Func,
    Extern,
}

/// `charCodeAtFrom`'s answer: `step << 32 | i`, `step` 1 when it steps from `at` at `pos`.
fn from_answer(i: u64, at: u64, pos: u64) -> u64 {
    let (i, at) = (i as i64, at as i64);
    let steps = pos != NO_POS && (at == i || at + 1 == i);
    (steps as u64) << 32 | (i as u64 & 0xffff)
}

/// The object's entry points as the interpreter calls them; every other extern answers 0.
#[derive(Default)]
struct TestHost;

impl Host for TestHost {
    fn call(&mut self, ext: &ExternFn, args: &[u64], _mem: &mut Memory) -> Result<u64, Trap> {
        Ok(match ext.symbol.as_str() {
            CHAR_CODE_AT_FROM_ENTRY => from_answer(args[1], args[2], args[3]),
            _ => 0,
        })
    }
}

/// `charCodeAtWide(p, i)`: 0. `@noInline`, as std's.
fn wide() -> Function {
    let mut f = FuncBuilder::internal(
        &velt_vir::mangle::mangle(WIDE),
        &[Ty::Ptr, Ty::I64],
        Ty::I64,
    );
    let b = f.block();
    f.ret(b, int(0, Ty::I64));
    let mut f = f.finish();
    f.inline = Inline::Never;
    f
}

/// `charCodeAtFrom(p, i, at, pos)`: [`from_answer`]. `@noInline`, as std's.
fn from() -> Function {
    let mut f = FuncBuilder::internal(
        &velt_vir::mangle::mangle(FROM),
        &[Ty::Ptr, Ty::I64, Ty::I64, Ty::U64],
        Ty::U64,
    );
    let (i, at, pos) = (f.param(1), f.param(2), f.param(3));
    let (entry, check, step, none) = (f.block(), f.block(), f.block(), f.block());
    let has = f.local(Ty::Bool);
    f.assign(
        entry,
        has,
        bin(BinOp::Ne, copy_local(pos), int(NO_POS as i128, Ty::U64)),
    );
    f.branch(entry, has, check, none);
    let (same, next, near) = (f.local(Ty::Bool), f.local(Ty::I64), f.local(Ty::Bool));
    f.assign(check, same, bin(BinOp::Eq, copy_local(at), copy_local(i)));
    f.assign(
        check,
        next,
        bin(BinOp::Add, copy_local(at), int(1, Ty::I64)),
    );
    f.assign(check, near, bin(BinOp::Eq, copy_local(next), copy_local(i)));
    let either = f.local(Ty::Bool);
    f.assign(
        check,
        either,
        bin(BinOp::BitOr, copy_local(same), copy_local(near)),
    );
    f.branch(check, either, step, none);
    let (low, r) = (f.local(Ty::U64), f.local(Ty::U64));
    for (b, steps) in [(step, 1i128), (none, 0)] {
        f.assign(b, low, Rvalue::Cast(copy_local(i), Ty::U64));
        f.assign(
            b,
            low,
            bin(BinOp::BitAnd, copy_local(low), int(0xffff, Ty::U64)),
        );
        f.assign(
            b,
            r,
            bin(BinOp::BitOr, copy_local(low), int(steps << 32, Ty::U64)),
        );
        f.ret(b, copy_local(r));
    }
    let mut f = f.finish();
    f.inline = Inline::Never;
    f
}

/// A program whose `f(n)` sums `charCodeAtWide(p, i)` for `i` in `0..n` (twice for `TwoCalls`
/// and `Nested`), and the functions and externs it calls.
fn program(extra: Extra, form: Form) -> Program {
    let mut pb = ProgramBuilder::new();
    let push = pb.ext(
        "velt_hook_str_push_byte",
        &[Ty::Ptr, Ty::U8],
        Ty::Unit,
        false,
    );
    let clone = pb.ext("velt_hook_str_clone", &[Ty::Ptr, Ty::Ptr], Ty::Unit, false);
    let append = pb.ext("velt_hook_str_append", &[Ty::Ptr, Ty::Ptr], Ty::Unit, false);
    let concat = pb.ext(
        "velt_hook_str_concat",
        &[Ty::Ptr, Ty::Ptr, Ty::Ptr],
        Ty::Unit,
        false,
    );
    let slice = pb.ext(
        "velt_hook_string_slice",
        &[Ty::Ptr, Ty::I64, Ty::I64, Ty::Ptr],
        Ty::Unit,
        false,
    );
    let strbuf_new = pb.ext("velt_hook_strbuf_new", &[Ty::U64, Ty::Ptr], Ty::Unit, false);
    let push_text = pb.ext(
        "velt_hook_str_push_text",
        &[Ty::Ptr, Ty::Ptr],
        Ty::Unit,
        false,
    );
    let read_callee = match form {
        Form::Func => {
            let w = pb.add(wide());
            pb.add(from());
            Callee::Func(w)
        }
        Form::Extern => {
            Callee::Extern(pb.ext(CHAR_CODE_AT_ENTRY, &[Ty::Ptr, Ty::I64], Ty::I64, false))
        }
    };
    let env = pb.agg("env", 8, 8, &[(Ty::Ptr, 0)]);
    let opt = pb.agg("opt", 32, 8, &[(Ty::U64, 0), (Ty::Agg(STR), 8)]);
    // `id(p) = p`, and `stash(p, at)`: `*at = p`.
    let id = pb.add({
        let mut t = FuncBuilder::internal("id", &[Ty::Ptr], Ty::Ptr);
        let b = t.block();
        t.ret(b, copy_local(t.param(0)));
        t.finish()
    });
    let stash = pb.add({
        let mut t = FuncBuilder::internal("stash", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
        let b = t.block();
        let (q, at) = (t.param(0), t.param(1));
        t.push(
            b,
            Stmt::Assign(deref(at, Ty::Ptr), Rvalue::Use(copy_local(q))),
        );
        t.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        t.finish()
    });
    let touch = pb.add({
        let mut t = FuncBuilder::internal("touch", &[], Ty::Unit);
        let b = t.block();
        t.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        t.finish()
    });
    let params: &[Ty] = if in_memory(extra) {
        &[Ty::I64, Ty::Ptr, Ty::Ptr]
    } else {
        &[Ty::I64]
    };
    let mut f = FuncBuilder::new("f", params, Ty::I64, Linkage::Export);
    let n = f.param(0);
    let entry = f.block();
    let s = f.local(Ty::Agg(STR));
    let o = f.local(Ty::Agg(opt));
    let p = match extra {
        Extra::MovingPointer | Extra::FieldOfLocal | Extra::FieldOfLocalWritten => f.local(Ty::Ptr),
        Extra::FieldOfLocalTwice => {
            let p = f.local(Ty::Ptr);
            f.assign(entry, p, Rvalue::AddrOf(field(o, 1)));
            p
        }
        _ if in_memory(extra) => f.param(1),
        _ => {
            let p = f.local(Ty::Ptr);
            f.assign(entry, p, Rvalue::AddrOf(Place::local(s)));
            let twice = [
                Extra::AppendFromBase,
                Extra::AppendToBase,
                Extra::SliceIntoBase,
            ];
            if twice.contains(&extra) {
                // Another way to the same address, so what holds the string is not told from it.
                let same = f.local(Ty::Ptr);
                f.assign(entry, same, Rvalue::AddrOf(Place::local(s)));
                f.assign(entry, p, Rvalue::Use(copy_local(same)));
            }
            p
        }
    };
    let acc = f.local(Ty::I64);
    f.assign(entry, acc, Rvalue::Use(int(0, Ty::I64)));
    let d = f.local(Ty::I64);
    let read = |f: &mut FuncBuilder, at: BlockId, i: Local, d: Local| -> BlockId {
        let args = vec![copy_local(p), copy_local(i)];
        let next = f.call(at, read_callee.clone(), args, Some(d));
        f.assign(next, acc, bin(BinOp::Add, copy_local(acc), copy_local(d)));
        next
    };
    let i = f.local(Ty::I64);
    let mut start = entry;
    // Where the escaping shapes leave a pointer to the string, which the loop stores through.
    let back = f.local(Ty::Ptr);
    match extra {
        Extra::EscapesTaken => {
            let (q, pq) = (f.local(Ty::Ptr), f.local(Ty::Ptr));
            f.assign(entry, pq, Rvalue::AddrOf(Place::local(q)));
            f.assign(entry, q, Rvalue::Use(copy_local(p)));
            f.assign(entry, back, Rvalue::Use(copy_place(deref(pq, Ty::Ptr))));
        }
        Extra::EscapesAggregate => {
            let e = f.local(Ty::Agg(env));
            f.assign(entry, e, Rvalue::Aggregate(env, vec![copy_local(p)]));
            f.assign(entry, back, Rvalue::Use(copy_place(field(e, 0))));
        }
        Extra::EscapesCall => {
            start = f.call(entry, Callee::Func(id), vec![copy_local(p)], Some(back));
        }
        Extra::EscapesIndirect => {
            let (e, pe) = (f.local(Ty::Ptr), f.local(Ty::Ptr));
            f.assign(entry, pe, Rvalue::AddrOf(Place::local(e)));
            let callee = Callee::Ptr {
                target: Operand::Const(Const::Func(stash), Ty::Ptr),
                params: vec![Ty::Ptr, Ty::Ptr],
                ret: Ty::Unit,
            };
            start = f.call(entry, callee, vec![copy_local(p), copy_local(pe)], None);
            f.assign(start, back, Rvalue::Use(copy_local(e)));
        }
        _ => {}
    }
    if extra == Extra::NoLoop {
        f.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
        start = read(&mut f, entry, i, d);
    }
    // The outer loop of `Nested`: `j` in 0..2 around the loop below.
    let j = f.local(Ty::I64);
    let (outer_head, outer_latch) = (f.block(), f.block());
    let nested = extra == Extra::Nested;
    if nested {
        f.assign(start, j, Rvalue::Use(int(0, Ty::I64)));
        f.goto(start, outer_head);
        start = outer_head;
    }
    let (head, body, exit) = (f.block(), f.block(), f.block());
    f.assign(start, i, Rvalue::Use(int(0, Ty::I64)));
    f.goto(start, head);
    let c = f.local(Ty::Bool);
    f.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    f.branch(head, c, body, if nested { outer_latch } else { exit });
    if extra == Extra::MovingPointer {
        let q = f.param(1);
        let at = bin(BinOp::PtrAdd, copy_local(q), int(0, Ty::U64));
        f.assign(body, p, at);
    }
    if matches!(
        extra,
        Extra::FieldOfLocal | Extra::FieldOfLocalTwice | Extra::FieldOfLocalWritten
    ) {
        f.assign(body, p, Rvalue::AddrOf(field(o, 1)));
        if extra == Extra::FieldOfLocalWritten {
            f.push(
                body,
                Stmt::Assign(field(o, 0), Rvalue::Use(int(0, Ty::U64))),
            );
        }
    }
    let mut at = read(&mut f, body, i, d);
    if extra == Extra::TwoCalls {
        let d2 = f.local(Ty::I64);
        at = read(&mut f, at, i, d2);
    }
    match extra {
        Extra::AssignField => {
            f.push(
                at,
                Stmt::Assign(field(s, 1), Rvalue::Cast(copy_local(i), Ty::U64)),
            );
        }
        Extra::AssignWhole => {
            let s2 = f.local(Ty::Agg(STR));
            let zero = vec![int(0, Ty::U64), int(0, Ty::U64), int(0, Ty::U64)];
            f.assign(entry, s2, Rvalue::Aggregate(STR, zero));
            f.assign(at, s, Rvalue::Use(copy_local(s2)));
        }
        Extra::PassToExtern => {
            at = f.call(
                at,
                Callee::Extern(push),
                vec![copy_local(p), int(1, Ty::U8)],
                None,
            );
        }
        Extra::CloneFrom => {
            let t = f.local(Ty::Agg(STR));
            let tp = f.local(Ty::Ptr);
            f.assign(at, tp, Rvalue::AddrOf(Place::local(t)));
            at = f.call(
                at,
                Callee::Extern(clone),
                vec![copy_local(p), copy_local(tp)],
                None,
            );
        }
        Extra::CallFunc => {
            at = f.call(at, Callee::Func(touch), vec![], None);
        }
        Extra::Escapes => {
            let e = f.local(Ty::Ptr);
            let pe = f.local(Ty::Ptr);
            f.assign(entry, pe, Rvalue::AddrOf(Place::local(e)));
            f.push(
                entry,
                Stmt::Assign(deref(pe, Ty::Ptr), Rvalue::Use(copy_local(p))),
            );
            let s2 = f.local(Ty::Agg(STR));
            let zero = vec![int(0, Ty::U64), int(0, Ty::U64), int(0, Ty::U64)];
            f.assign(entry, s2, Rvalue::Aggregate(STR, zero));
            let back = f.local(Ty::Ptr);
            f.assign(at, back, Rvalue::Use(copy_place(deref(pe, Ty::Ptr))));
            f.push(
                at,
                Stmt::Assign(deref(back, Ty::Agg(STR)), Rvalue::Use(copy_local(s2))),
            );
        }
        Extra::EscapesTaken
        | Extra::EscapesAggregate
        | Extra::EscapesCall
        | Extra::EscapesIndirect => {
            let s2 = f.local(Ty::Agg(STR));
            let zero = vec![int(0, Ty::U64), int(0, Ty::U64), int(0, Ty::U64)];
            f.assign(entry, s2, Rvalue::Aggregate(STR, zero));
            f.push(
                at,
                Stmt::Assign(deref(back, Ty::Agg(STR)), Rvalue::Use(copy_local(s2))),
            );
        }
        Extra::AppendFrom | Extra::AppendTo | Extra::AppendFromBase | Extra::AppendToBase => {
            // `t`, a local string of the loop's own, or `&l` through a pointer of its own.
            let (t, tp) = (f.local(Ty::Agg(STR)), f.local(Ty::Ptr));
            let target = if extra == Extra::AppendToBase { s } else { t };
            f.assign(entry, tp, Rvalue::AddrOf(Place::local(target)));
            let args = match extra {
                Extra::AppendTo => vec![copy_local(p), copy_local(tp)],
                _ => vec![copy_local(tp), copy_local(p)],
            };
            at = f.call(at, Callee::Extern(append), args, None);
        }
        Extra::ConcatFrom | Extra::ConcatInto | Extra::SliceFrom | Extra::SliceIntoBase => {
            let (t, tp) = (f.local(Ty::Agg(STR)), f.local(Ty::Ptr));
            let target = if extra == Extra::SliceIntoBase { s } else { t };
            f.assign(entry, tp, Rvalue::AddrOf(Place::local(target)));
            let (callee, args) = match extra {
                Extra::ConcatFrom => (concat, vec![copy_local(p), copy_local(p), copy_local(tp)]),
                Extra::ConcatInto => (concat, vec![copy_local(tp), copy_local(tp), copy_local(p)]),
                _ => {
                    let (a, b) = (int(0, Ty::I64), int(1, Ty::I64));
                    (slice, vec![copy_local(p), a, b, copy_local(tp)])
                }
            };
            at = f.call(at, Callee::Extern(callee), args, None);
        }
        Extra::BuilderFrom | Extra::BuilderGets => {
            let (t, tp) = (f.local(Ty::Agg(STR)), f.local(Ty::Ptr));
            f.assign(entry, tp, Rvalue::AddrOf(Place::local(t)));
            let (callee, args) = match extra {
                Extra::BuilderFrom => (strbuf_new, vec![int(16, Ty::U64), copy_local(tp)]),
                _ => (push_text, vec![copy_local(tp), copy_local(p)]),
            };
            at = f.call(at, Callee::Extern(callee), args, None);
        }
        Extra::StoreString => {
            let q = f.param(2);
            let s2 = f.local(Ty::Agg(STR));
            let zero = vec![int(0, Ty::U64), int(0, Ty::U64), int(0, Ty::U64)];
            f.assign(entry, s2, Rvalue::Aggregate(STR, zero));
            f.push(
                at,
                Stmt::Assign(deref(q, Ty::Agg(STR)), Rvalue::Use(copy_local(s2))),
            );
        }
        _ => {}
    }
    f.assign(at, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    f.goto(at, head);
    if nested {
        let c2 = f.local(Ty::Bool);
        f.assign(
            outer_latch,
            j,
            bin(BinOp::Add, copy_local(j), int(1, Ty::I64)),
        );
        f.assign(
            outer_latch,
            c2,
            bin(BinOp::Lt, copy_local(j), int(2, Ty::I64)),
        );
        f.branch(outer_latch, c2, outer_head, exit);
    }
    f.ret(exit, copy_local(acc));
    pb.add(f.finish());
    let p = pb.finish();
    assert_valid(&p);
    p
}

/// Whether `f` takes the string's pointer as a parameter (and another pointer after it).
fn in_memory(extra: Extra) -> bool {
    matches!(
        extra,
        Extra::Param
            | Extra::StoreString
            | Extra::MovingPointer
            | Extra::AppendFrom
            | Extra::ConcatFrom
            | Extra::ConcatInto
            | Extra::SliceFrom
            | Extra::BuilderFrom
            | Extra::BuilderGets
            | Extra::AppendTo
    )
}

/// `program(extra, form)` before and after the pass, and whether it changed `f`.
fn run_pass(extra: Extra, form: Form) -> (Program, Program, bool) {
    let p = program(extra, form);
    let mut q = p.clone();
    let cursor = Cursor::find(&mut q).expect("charCodeAtWide is in the program");
    let aggs = q.aggs.clone();
    let f = q.funcs.iter().position(|f| f.symbol == "f").unwrap();
    let changed = run(&aggs, &cursor, &mut q.funcs[f]);
    crate::simplify_cfg::run(&mut q.funcs[f]);
    assert_valid(&q);
    (p, q, changed)
}

/// `f(n)` in `program`, with every string zeroed and every pointer parameter at a string.
fn sum(program: &Program, extra: Extra, n: u64) -> i64 {
    let mut interp = Interp::new(program, TestHost);
    let mut args = vec![n];
    if in_memory(extra) {
        let a = interp.mem.alloc_heap(24, 8).unwrap();
        let b = interp.mem.alloc_heap(24, 8).unwrap();
        args.extend([a, b]);
    }
    interp.call_symbol("f", &args).expect("f runs") as i64
}

const FORMS: [Form; 2] = [Form::Func, Form::Extern];

#[path = "char_cursor_ascii_tests.rs"]
mod ascii;

#[test]
fn a_loop_over_a_string_it_keeps_steps_from_its_last_read() {
    for form in FORMS {
        for extra in [
            Extra::Nothing,
            Extra::Param,
            Extra::CloneFrom,
            Extra::FieldOfLocal,
            Extra::FieldOfLocalTwice,
        ] {
            let (p, q, changed) = run_pass(extra, form);
            assert!(changed, "{extra:?} {form:?}");
            assert_eq!(sum(&p, extra, 6), 0, "{extra:?} {form:?} before");
            assert_eq!(sum(&q, extra, 6), 5, "{extra:?} {form:?} after");
            assert_eq!(
                sum(&q, extra, 0),
                0,
                "{extra:?} {form:?} without iterations"
            );
        }
    }
}

#[test]
fn a_read_outside_a_loop_stays_as_it_was() {
    for form in FORMS {
        let (_, q, changed) = run_pass(Extra::NoLoop, form);
        assert!(changed);
        let cursor = Cursor::find(&mut q.clone()).unwrap();
        let f = q.funcs.iter().find(|f| f.symbol == "f").unwrap();
        let plain = (f.blocks.iter())
            .filter(|b| wide_call(&cursor, &b.term).is_some())
            .count();
        // The read in front of the loop; the loop's steps.
        assert_eq!(plain, 1, "{form:?}");
        assert_eq!(sum(&q, Extra::NoLoop, 6), 5, "{form:?}");
    }
}

#[test]
fn each_read_steps_from_its_own_last_one() {
    for form in FORMS {
        let (_, q, changed) = run_pass(Extra::TwoCalls, form);
        assert!(changed);
        assert_eq!(sum(&q, Extra::TwoCalls, 5), 8, "{form:?}");
    }
}

#[test]
fn a_loop_entered_again_starts_over() {
    for form in FORMS {
        let (_, q, changed) = run_pass(Extra::Nested, form);
        assert!(changed);
        assert_eq!(sum(&q, Extra::Nested, 4), 6, "{form:?}");
    }
}

#[test]
fn a_loop_that_may_change_its_string_keeps_the_plain_call() {
    for form in FORMS {
        for extra in [
            Extra::AssignField,
            Extra::FieldOfLocalWritten,
            Extra::AssignWhole,
            Extra::PassToExtern,
            Extra::MovingPointer,
            Extra::StoreString,
            Extra::Escapes,
            Extra::EscapesTaken,
            Extra::EscapesAggregate,
            Extra::EscapesCall,
            Extra::EscapesIndirect,
        ] {
            let (p, q, changed) = run_pass(extra, form);
            assert!(!changed, "{extra:?} {form:?}");
            assert_eq!(sum(&q, extra, 6), sum(&p, extra, 6), "{extra:?} {form:?}");
        }
    }
}

#[test]
fn a_loop_that_appends_its_string_s_pieces_to_another_steps_from_its_last_read() {
    // #2223: `escapeHtml(s)` slices its parameter and appends the pieces to a local.
    for form in FORMS {
        for extra in [
            Extra::AppendFrom,
            Extra::ConcatFrom,
            Extra::SliceFrom,
            Extra::BuilderFrom,
            Extra::AppendFromBase,
        ] {
            let (p, q, changed) = run_pass(extra, form);
            assert!(changed, "{extra:?} {form:?}");
            assert_eq!(sum(&p, extra, 6), 0, "{extra:?} {form:?} before");
            assert_eq!(sum(&q, extra, 6), 5, "{extra:?} {form:?} after");
        }
    }
}

#[test]
fn a_loop_that_appends_to_its_own_string_keeps_the_plain_call() {
    for form in FORMS {
        for extra in [
            Extra::AppendTo,
            Extra::AppendToBase,
            Extra::ConcatInto,
            Extra::SliceIntoBase,
            Extra::BuilderGets,
        ] {
            let (p, q, changed) = run_pass(extra, form);
            assert!(!changed, "{extra:?} {form:?}");
            assert_eq!(sum(&q, extra, 6), sum(&p, extra, 6), "{extra:?} {form:?}");
        }
    }
}

#[test]
fn a_borrowed_string_s_loop_calls_no_velt_function_but_the_translation() {
    // A local's loop may call a Velt function that is not handed the local's address.
    let (_, _, changed) = run_pass(Extra::CallFunc, Form::Func);
    assert!(changed);
    // A parameter's may not: insert a call of `touch` after the read.
    let mut p = program(Extra::Param, Form::Func);
    let f = p.funcs.iter().position(|f| f.symbol == "f").unwrap();
    let touch = FuncId(p.funcs.iter().position(|f| f.symbol == "touch").unwrap() as u32);
    let body = (p.funcs[f].blocks.iter())
        .position(|b| matches!(&b.term, Terminator::Call { .. }))
        .unwrap();
    let Terminator::Call { next, .. } = p.funcs[f].blocks[body].term.clone() else {
        unreachable!()
    };
    let after = p.funcs[f].blocks[next.0 as usize].clone();
    let rest = add_block(&mut p.funcs[f], after.stmts, after.term);
    p.funcs[f].blocks[next.0 as usize] = velt_vir::vir::BasicBlock {
        stmts: vec![],
        term: Terminator::Call {
            callee: Callee::Func(touch),
            args: vec![],
            dest: None,
            next: rest,
            unwind: None,
        },
    };
    assert_valid(&p);
    let cursor = Cursor::find(&mut p).unwrap();
    let aggs = p.aggs.clone();
    assert!(!run(&aggs, &cursor, &mut p.funcs[f]));
}

#[test]
fn the_backend_inlines_char_code_at_from_once_the_pass_has_run_and_wide_stays_out_of_line() {
    let mut p = program(Extra::Nothing, Form::Func);
    let at = |p: &Program, name: &str| {
        let name = velt_vir::mangle::mangle(name);
        p.funcs.iter().position(|f| f.symbol == name).unwrap()
    };
    let (w, f) = (at(&p, WIDE), at(&p, FROM));
    assert_eq!(p.funcs[w].inline, Inline::Never);
    assert_eq!(p.funcs[f].inline, Inline::Never);
    Cursor::find(&mut p).unwrap();
    // A release build serves `charCodeAtWide` from std's object, as it does every function std
    // marks `@noInline`: the program's VIR must keep saying so.
    assert_eq!(p.funcs[w].inline, Inline::Never);
    assert_eq!(p.funcs[f].inline, Inline::Always);
}

#[test]
fn the_object_s_entry_point_is_declared_once() {
    let mut p = program(Extra::Nothing, Form::Extern);
    let count = |p: &Program| {
        (p.externs.iter())
            .filter(|e| e.symbol == CHAR_CODE_AT_FROM_ENTRY)
            .count()
    };
    assert_eq!(count(&p), 0);
    Cursor::find(&mut p).unwrap();
    assert_eq!(count(&p), 1);
    Cursor::find(&mut p).unwrap();
    assert_eq!(count(&p), 1);
    let e = p
        .externs
        .iter()
        .find(|e| e.symbol == CHAR_CODE_AT_FROM_ENTRY)
        .unwrap();
    assert_eq!(e.params, [Ty::Ptr, Ty::I64, Ty::I64, Ty::U64]);
    assert_eq!(e.ret, Ty::U64);
}

#[test]
fn a_program_without_char_code_at_has_nothing_to_do() {
    let mut p = program(Extra::Nothing, Form::Func);
    let name = velt_vir::mangle::mangle(WIDE);
    let at = p.funcs.iter().position(|f| f.symbol == name).unwrap();
    p.funcs[at].symbol = "other".into();
    assert!(Cursor::find(&mut p).is_none());
}

#[test]
fn the_slice_it_recognizes_is_the_string_slice_hook() {
    // Named as a std item (recognized, not called), it must stay the hook's item.
    assert_eq!(SLICE_WIDE, velt_common::std_hook!(string_slice));
    assert!(CUT_WIDE.starts_with(velt_common::std_module!(lang_string_positions)));
}
