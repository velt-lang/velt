//! Unit tests for borrowed string copies on hand-built VIR shaped like `const s = this.src;`
//! followed by reads of `s`'s text and its drop.

use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::math::STR_COMPARE_ENTRY;
use velt_vir::vir::{AggId, BlockId, Const, FuncId};

/// What runs between the copy and the read of its text (or, for `AfterRead`, between the read
/// and the drop).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Between {
    Nothing,
    /// A store to another field of the object holding the source.
    StoreOtherField,
    /// A store to the source field itself.
    StoreSource,
    /// A store through a pointer of unknown type (`*q = 0` as `u64`).
    StoreUnknown,
    /// A call of a runtime function that may write anything.
    UnknownExtern,
    /// A call of a Velt function.
    VeltCall,
    /// A call of a function that only reads (the entry of the order of strings, handed the
    /// copy and the source).
    ReadOnlyExtern,
    /// The copy's address stored into the object.
    AddressEscapes,
    /// The copy's address passed to a runtime function that may keep or change it.
    AddressToUnknownExtern,
    /// An unknown call on one branch only, both branches then reading the text.
    UnknownCallOnOneBranch,
    /// An unknown call after the last read, before the drop.
    UnknownCallAfterRead,
    /// The copy moved into the object (a whole-string store).
    MovedOut,
    /// The source field written in a loop that reads the copy again after it.
    StoreSourceInLoop,
    /// The copy's address passed to a Velt function that only reads (`read_only.rs`).
    ReadOnlyVeltCall,
    /// The same, to a Velt function that calls one that only reads.
    ReadOnlyVeltChain,
    /// The same, to a Velt function that only reads and calls itself.
    ReadOnlyVeltRecursive,
    /// The copy's address passed to a Velt function that only reads but returns a pointer.
    VeltCallReturningPointer,
    /// The copy's address passed to a Velt function that calls a runtime function that may write.
    VeltCallOfUnknownExtern,
    /// The copy's address passed to a Velt function that writes through it.
    VeltCallWritingThroughArgument,
    /// The copy's address passed to a Velt function that calls one that writes through it.
    VeltCallOfWriter,
    /// The copy's address passed to a Velt function that stores a call's result through it.
    VeltCallStoringResultThroughArgument,
    /// The copy's address passed to a Velt function that fills memory through it (`MemSet`).
    VeltCallFillingThroughArgument,
    /// The copy's address passed to a Velt function that makes an indirect call.
    VeltCallOfIndirect,
}

struct Kit {
    pb: ProgramBuilder,
    obj: AggId,
    clone: ExternId,
    drop: ExternId,
    eq: ExternId,
    other: ExternId,
    callee: FuncId,
    /// Velt functions of `(ptr, ptr)` for the `ReadOnlyVelt…` and `VeltCall…` cases, by case.
    readers: Vec<(Between, FuncId)>,
}

fn kit() -> Kit {
    let mut pb = ProgramBuilder::new();
    let obj = pb.agg(
        "Scanner object",
        32,
        8,
        &[(Ty::Agg(STR_AGG), 0), (Ty::U64, 24)],
    );
    let clone = pb.ext(STR_CLONE, &[Ty::Ptr, Ty::Ptr], Ty::Unit, false);
    let drop = pb.ext(STR_DROP, &[Ty::Ptr], Ty::Unit, false);
    let eq = pb.ext(STR_COMPARE_ENTRY, &[Ty::Ptr, Ty::Ptr], Ty::I32, false);
    let other = pb.ext("velt_rt_str_append", &[Ty::Ptr, Ty::Ptr], Ty::Unit, false);
    let mut fb = FuncBuilder::internal("g", &[Ty::Ptr], Ty::Unit);
    let b = fb.block();
    fb.push(
        b,
        Stmt::Assign(field_of(fb.param(0), obj, 1), Rvalue::Use(int(9, Ty::U64))),
    );
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let callee = pb.add(fb.finish());
    let readers = readers(&mut pb, eq, other);
    Kit {
        pb,
        obj,
        clone,
        drop,
        eq,
        other,
        callee,
        readers,
    }
}

/// `r(a, b)`: reads the first byte of the text of the string at `a` and compares the strings at
/// `a` and `b` (a read-only runtime call); then `last` ends it.
fn reader(
    name: &str,
    ret: Ty,
    eq: ExternId,
    last: impl FnOnce(&mut FuncBuilder, BlockId, Local, Local),
) -> Function {
    let mut fb = FuncBuilder::internal(name, &[Ty::Ptr, Ty::Ptr], ret);
    let (a, b) = (fb.param(0), fb.param(1));
    let entry = fb.block();
    let (w0, dp, byte, r) = (
        fb.local(Ty::U64),
        fb.local(Ty::Ptr),
        fb.local(Ty::U8),
        fb.local(Ty::I32),
    );
    let text = Place {
        local: a,
        proj: vec![Proj::Deref(Ty::Agg(STR_AGG)), Proj::Field(0)],
    };
    fb.assign(entry, w0, Rvalue::Use(copy_place(text)));
    fb.assign(entry, dp, Rvalue::Cast(copy_local(w0), Ty::Ptr));
    fb.assign(entry, byte, Rvalue::Use(copy_place(deref(dp, Ty::U8))));
    let next = fb.call(
        entry,
        Callee::Extern(eq),
        vec![copy_local(a), copy_local(b)],
        Some(r),
    );
    last(&mut fb, next, a, b);
    fb.finish()
}

/// The Velt functions the `ReadOnlyVelt…` and `VeltCall…` cases call.
fn readers(pb: &mut ProgramBuilder, eq: ExternId, other: ExternId) -> Vec<(Between, FuncId)> {
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let only = pb.add(reader("only_reads", Ty::Unit, eq, |fb, b, _, _| {
        fb.ret(b, unit())
    }));
    let chain = pb.add(reader("calls_a_reader", Ty::Unit, eq, |fb, b, a, c| {
        let after = fb.call(
            b,
            Callee::Func(only),
            vec![copy_local(a), copy_local(c)],
            None,
        );
        fb.ret(after, unit());
    }));
    let me = pb.reserve();
    pb.set(
        me,
        reader("reads_recursively", Ty::Unit, eq, |fb, b, a, c| {
            let flag = fb.local(Ty::Bool);
            fb.assign(b, flag, bin(BinOp::Eq, copy_local(a), copy_local(c)));
            let (again, out) = (fb.block(), fb.block());
            fb.branch(b, flag, out, again);
            let after = fb.call(
                again,
                Callee::Func(me),
                vec![copy_local(c), copy_local(c)],
                None,
            );
            fb.goto(after, out);
            fb.ret(out, unit());
        }),
    );
    let recursive = me;
    let pointer = pb.add(reader("returns_a_pointer", Ty::Ptr, eq, |fb, b, a, _| {
        fb.ret(b, copy_local(a))
    }));
    let unknown = pb.add(reader("calls_unknown", Ty::Unit, eq, |fb, b, a, c| {
        let after = fb.call(
            b,
            Callee::Extern(other),
            vec![copy_local(a), copy_local(c)],
            None,
        );
        fb.ret(after, unit());
    }));
    let writes = pb.add(reader("writes_through", Ty::Unit, eq, |fb, b, a, _| {
        fb.push(
            b,
            Stmt::Assign(deref(a, Ty::U64), Rvalue::Use(int(0, Ty::U64))),
        );
        fb.ret(b, unit());
    }));
    let calls_writer = pb.add(reader("calls_a_writer", Ty::Unit, eq, |fb, b, a, c| {
        let after = fb.call(
            b,
            Callee::Func(writes),
            vec![copy_local(a), copy_local(c)],
            None,
        );
        fb.ret(after, unit());
    }));
    let stores_result = pb.add(reader(
        "stores_a_result_through",
        Ty::Unit,
        eq,
        |fb, b, a, c| {
            let next = fb.block();
            fb.term(
                b,
                Terminator::Call {
                    callee: Callee::Extern(eq),
                    args: vec![copy_local(a), copy_local(c)],
                    dest: Some(deref(a, Ty::I32)),
                    next,
                    unwind: None,
                },
            );
            fb.ret(next, unit());
        },
    ));
    let fills = pb.add(reader("fills_through", Ty::Unit, eq, |fb, b, a, _| {
        fb.push(
            b,
            Stmt::MemSet {
                dst: copy_local(a),
                byte: int(0, Ty::U8),
                len: int(8, Ty::U64),
            },
        );
        fb.ret(b, unit());
    }));
    let indirect = pb.add(reader("calls_indirectly", Ty::Unit, eq, |fb, b, _, c| {
        let callee = Callee::Ptr {
            target: copy_local(c),
            params: vec![],
            ret: Ty::Unit,
        };
        let after = fb.call(b, callee, vec![], None);
        fb.ret(after, unit());
    }));
    vec![
        (Between::ReadOnlyVeltCall, only),
        (Between::ReadOnlyVeltChain, chain),
        (Between::ReadOnlyVeltRecursive, recursive),
        (Between::VeltCallReturningPointer, pointer),
        (Between::VeltCallOfUnknownExtern, unknown),
        (Between::VeltCallWritingThroughArgument, writes),
        (Between::VeltCallOfWriter, calls_writer),
        (Between::VeltCallStoringResultThroughArgument, stores_result),
        (Between::VeltCallFillingThroughArgument, fills),
        (Between::VeltCallOfIndirect, indirect),
    ]
}

/// `(*p as obj).n`
fn field_of(p: Local, obj: AggId, n: u32) -> Place {
    Place {
        local: p,
        proj: vec![Proj::Deref(Ty::Agg(obj)), Proj::Field(n)],
    }
}

/// `s = &(*this).0; clone(s, &m); …; byte = *(m.0 as ptr); drop(&m); return byte`, with
/// `between` placed as its doc says. `gated` builds the copy and drop as lowering's
/// `str_share` / `str_drop` do (a branch on the count, the plain copy, the zeroing).
fn program(between: Between, gated: bool) -> Program {
    let mut kit = kit();
    let obj = kit.obj;
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr], Ty::U8);
    let this = fb.param(0);
    let entry = fb.block();
    let (s, m, t) = (
        fb.local(Ty::Ptr),
        fb.local(Ty::Agg(STR_AGG)),
        fb.local(Ty::Ptr),
    );
    fb.assign(entry, s, Rvalue::AddrOf(field_of(this, obj, 0)));
    fb.assign(entry, t, Rvalue::AddrOf(Place::local(m)));
    let copied = if gated {
        let (w2, heap) = (fb.local(Ty::I64), fb.local(Ty::Bool));
        let w2_place = Place {
            local: s,
            proj: vec![Proj::Deref(Ty::Agg(STR_AGG)), Proj::Field(2)],
        };
        fb.assign(entry, w2, Rvalue::Cast(copy_place(w2_place), Ty::I64));
        fb.assign(entry, heap, bin(BinOp::Gt, copy_local(w2), int(0, Ty::I64)));
        let (counted, plain, join) = (fb.block(), fb.block(), fb.block());
        fb.branch(entry, heap, counted, plain);
        let after = fb.call(
            counted,
            Callee::Extern(kit.clone),
            vec![copy_local(s), copy_local(t)],
            None,
        );
        fb.goto(after, join);
        let from = Place {
            local: s,
            proj: vec![Proj::Deref(Ty::Agg(STR_AGG))],
        };
        fb.assign(plain, m, Rvalue::Use(copy_place(from)));
        fb.goto(plain, join);
        join
    } else {
        fb.call(
            entry,
            Callee::Extern(kit.clone),
            vec![copy_local(s), copy_local(t)],
            None,
        )
    };
    let mut b = copied;
    let read_text = |fb: &mut FuncBuilder, b: BlockId| {
        let (w0, dp, byte) = (fb.local(Ty::U64), fb.local(Ty::Ptr), fb.local(Ty::U8));
        fb.assign(b, w0, Rvalue::Use(copy_place(field(m, 0))));
        fb.assign(b, dp, Rvalue::Cast(copy_local(w0), Ty::Ptr));
        fb.assign(b, byte, Rvalue::Use(copy_place(deref(dp, Ty::U8))));
        byte
    };
    let unknown_call = |fb: &mut FuncBuilder, b: BlockId| {
        fb.call(
            b,
            Callee::Extern(kit.other),
            vec![copy_local(this), copy_local(this)],
            None,
        )
    };
    match between {
        Between::Nothing | Between::UnknownCallAfterRead => {}
        Between::StoreOtherField => fb.push(
            b,
            Stmt::Assign(field_of(this, obj, 1), Rvalue::Use(int(1, Ty::U64))),
        ),
        Between::StoreSource => {
            let mut w = field_of(this, obj, 0);
            w.proj.push(Proj::Field(0));
            fb.push(b, Stmt::Assign(w, Rvalue::Use(int(0, Ty::U64))));
        }
        Between::StoreUnknown => {
            let (w, q) = (fb.local(Ty::U64), fb.local(Ty::Ptr));
            fb.assign(b, w, Rvalue::Use(copy_place(field_of(this, obj, 1))));
            fb.assign(b, q, Rvalue::Cast(copy_local(w), Ty::Ptr));
            fb.push(
                b,
                Stmt::Assign(deref(q, Ty::U64), Rvalue::Use(int(0, Ty::U64))),
            );
        }
        Between::UnknownExtern => b = unknown_call(&mut fb, b),
        Between::VeltCall => {
            b = fb.call(b, Callee::Func(kit.callee), vec![copy_local(this)], None);
        }
        Between::ReadOnlyVeltCall
        | Between::ReadOnlyVeltChain
        | Between::ReadOnlyVeltRecursive
        | Between::VeltCallReturningPointer
        | Between::VeltCallOfUnknownExtern
        | Between::VeltCallWritingThroughArgument
        | Between::VeltCallOfWriter
        | Between::VeltCallStoringResultThroughArgument
        | Between::VeltCallFillingThroughArgument
        | Between::VeltCallOfIndirect => {
            let f = kit.readers.iter().find(|(c, _)| *c == between).unwrap().1;
            let args = vec![copy_local(t), copy_local(s)];
            let dest = (between == Between::VeltCallReturningPointer).then(|| fb.local(Ty::Ptr));
            b = fb.call(b, Callee::Func(f), args, dest);
        }
        Between::ReadOnlyExtern => {
            let r = fb.local(Ty::I32);
            let args = vec![copy_local(t), copy_local(s)];
            b = fb.call(b, Callee::Extern(kit.eq), args, Some(r));
        }
        Between::AddressEscapes => {
            let w = fb.local(Ty::U64);
            fb.assign(b, w, Rvalue::Cast(copy_local(t), Ty::U64));
            fb.push(
                b,
                Stmt::Assign(field_of(this, obj, 1), Rvalue::Use(copy_local(w))),
            );
        }
        Between::AddressToUnknownExtern => {
            b = fb.call(
                b,
                Callee::Extern(kit.other),
                vec![copy_local(t), copy_local(s)],
                None,
            );
        }
        Between::UnknownCallOnOneBranch => {
            let c = fb.local(Ty::Bool);
            fb.assign(
                b,
                c,
                bin(
                    BinOp::Gt,
                    copy_place(field_of(this, obj, 1)),
                    int(0, Ty::U64),
                ),
            );
            let (yes, no, join) = (fb.block(), fb.block(), fb.block());
            fb.branch(b, c, yes, no);
            let after = unknown_call(&mut fb, yes);
            fb.goto(after, join);
            fb.goto(no, join);
            b = join;
        }
        Between::MovedOut => fb.push(
            b,
            Stmt::Assign(field_of(this, obj, 0), Rvalue::Use(copy_local(m))),
        ),
        Between::StoreSourceInLoop => {
            // loop: read the text; write the source; until (*this).1 == 0
            let (head, exit) = (fb.block(), fb.block());
            fb.goto(b, head);
            read_text(&mut fb, head);
            let mut w = field_of(this, obj, 0);
            w.proj.push(Proj::Field(0));
            fb.push(head, Stmt::Assign(w, Rvalue::Use(int(0, Ty::U64))));
            let c = fb.local(Ty::Bool);
            fb.assign(
                head,
                c,
                bin(
                    BinOp::Eq,
                    copy_place(field_of(this, obj, 1)),
                    int(0, Ty::U64),
                ),
            );
            fb.branch(head, c, exit, head);
            b = exit;
        }
    }
    let byte = read_text(&mut fb, b);
    if between == Between::UnknownCallAfterRead {
        b = unknown_call(&mut fb, b);
    }
    let t2 = fb.local(Ty::Ptr);
    fb.assign(b, t2, Rvalue::AddrOf(Place::local(m)));
    let done = if gated {
        let (w2, heap) = (fb.local(Ty::I64), fb.local(Ty::Bool));
        fb.assign(b, w2, Rvalue::Cast(copy_place(field(m, 2)), Ty::I64));
        fb.assign(b, heap, bin(BinOp::Gt, copy_local(w2), int(0, Ty::I64)));
        let (counted, plain, join) = (fb.block(), fb.block(), fb.block());
        fb.branch(b, heap, counted, plain);
        let after = fb.call(
            counted,
            Callee::Extern(kit.drop),
            vec![copy_local(t2)],
            None,
        );
        fb.goto(after, join);
        for k in 0..3 {
            fb.push(
                plain,
                Stmt::Assign(field(m, k), Rvalue::Use(int(0, Ty::U64))),
            );
        }
        fb.goto(plain, join);
        join
    } else {
        fb.call(b, Callee::Extern(kit.drop), vec![copy_local(t2)], None)
    };
    fb.ret(done, copy_local(byte));
    kit.pb.add(fb.finish());
    kit.pb.finish()
}

/// Run the pass on the last function; returns whether it changed and the clone and drop calls
/// left.
fn borrow(mut p: Program) -> (bool, usize) {
    let rt = Runtime::find(&p);
    let last = p.funcs.len() - 1;
    let aggs = p.aggs.clone();
    let changed = run(&aggs, &rt, &mut p.funcs[last]);
    assert_valid(&p);
    let f = &p.funcs[last];
    let left = f
        .blocks
        .iter()
        .filter(|b| {
            matches!(&b.term, Terminator::Call { callee, .. }
                if rt.is(callee, rt.clone) || rt.is(callee, rt.drop))
        })
        .count();
    (changed, left)
}

#[track_caller]
fn assert_borrowed(between: Between) {
    for gated in [false, true] {
        assert_eq!(
            borrow(program(between, gated)),
            (true, 0),
            "{between:?}, gated: {gated}"
        );
    }
}

#[track_caller]
fn assert_kept(between: Between) {
    for gated in [false, true] {
        let (changed, left) = borrow(program(between, gated));
        assert!(!changed && left == 2, "{between:?}, gated: {gated}");
    }
}

#[test]
fn a_copy_only_read_borrows_its_source() {
    assert_borrowed(Between::Nothing);
}

#[test]
fn stores_to_other_fields_of_the_object_keep_the_borrow() {
    assert_borrowed(Between::StoreOtherField);
}

#[test]
fn read_only_runtime_calls_keep_the_borrow() {
    assert_borrowed(Between::ReadOnlyExtern);
}

#[test]
fn code_after_the_last_read_does_not_matter() {
    assert_borrowed(Between::UnknownCallAfterRead);
}

#[test]
fn a_write_to_the_source_keeps_the_clone() {
    assert_kept(Between::StoreSource);
    assert_kept(Between::StoreSourceInLoop);
}

#[test]
fn a_store_that_may_alias_keeps_the_clone() {
    assert_kept(Between::StoreUnknown);
}

#[test]
fn calls_that_may_write_keep_the_clone() {
    assert_kept(Between::UnknownExtern);
    assert_kept(Between::VeltCall);
    assert_kept(Between::UnknownCallOnOneBranch);
}

#[test]
fn an_escaping_copy_keeps_the_clone() {
    assert_kept(Between::AddressEscapes);
    assert_kept(Between::AddressToUnknownExtern);
    assert_kept(Between::MovedOut);
}

#[test]
fn the_borrow_is_a_plain_copy_and_the_drop_a_zeroing() {
    let mut p = program(Between::Nothing, false);
    let rt = Runtime::find(&p);
    let aggs = p.aggs.clone();
    let f = p.funcs.last_mut().expect("f");
    assert!(run(&aggs, &rt, f));
    let text = p.to_string();
    assert!(text.contains("_2 = (*_1 as agg#0)"), "{text}");
    assert!(text.contains("_2.0 = 0_u64"), "{text}");
    assert_eq!(count_calls(p.funcs.last().expect("f")), 0, "{text}");
}

#[test]
fn a_source_of_unknown_place_is_kept_across_stores_through_pointers() {
    // `f(s: ptr)`: clone(s, &m); *(s as u64) = 0 … the store may write the source.
    let mut kit = kit();
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr, Ty::Ptr], Ty::U8);
    let (s, q) = (fb.param(0), fb.param(1));
    let b = fb.block();
    let (m, t, t2) = (
        fb.local(Ty::Agg(STR_AGG)),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
    );
    fb.assign(b, t, Rvalue::AddrOf(Place::local(m)));
    let b = fb.call(
        b,
        Callee::Extern(kit.clone),
        vec![copy_local(s), copy_local(t)],
        None,
    );
    fb.push(
        b,
        Stmt::Assign(field_of(q, kit.obj, 1), Rvalue::Use(int(0, Ty::U64))),
    );
    let (w0, dp, byte) = (fb.local(Ty::U64), fb.local(Ty::Ptr), fb.local(Ty::U8));
    fb.assign(b, w0, Rvalue::Use(copy_place(field(m, 0))));
    fb.assign(b, dp, Rvalue::Cast(copy_local(w0), Ty::Ptr));
    fb.assign(b, byte, Rvalue::Use(copy_place(deref(dp, Ty::U8))));
    fb.assign(b, t2, Rvalue::AddrOf(Place::local(m)));
    let b = fb.call(b, Callee::Extern(kit.drop), vec![copy_local(t2)], None);
    fb.ret(b, copy_local(byte));
    kit.pb.add(fb.finish());
    assert_eq!(borrow(kit.pb.finish()), (false, 2));
}

#[test]
fn two_clones_meeting_in_one_local_through_a_shared_register_are_kept() {
    // if c { m1 = clone(s); w = m1.0 } else { m2 = clone(s); w = m2.0 }
    // x = { w, 0, 0 }; byte = *(x.0 as ptr); drop(&x)
    let mut kit = kit();
    let obj = kit.obj;
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr, Ty::Bool], Ty::U8);
    let (this, c) = (fb.param(0), fb.param(1));
    let entry = fb.block();
    let s = fb.local(Ty::Ptr);
    fb.assign(entry, s, Rvalue::AddrOf(field_of(this, obj, 0)));
    let (yes, no, join) = (fb.block(), fb.block(), fb.block());
    fb.branch(entry, c, yes, no);
    let w = fb.local(Ty::U64);
    for b in [yes, no] {
        let (m, t) = (fb.local(Ty::Agg(STR_AGG)), fb.local(Ty::Ptr));
        fb.assign(b, t, Rvalue::AddrOf(Place::local(m)));
        let after = fb.call(
            b,
            Callee::Extern(kit.clone),
            vec![copy_local(s), copy_local(t)],
            None,
        );
        fb.assign(after, w, Rvalue::Use(copy_place(field(m, 0))));
        fb.goto(after, join);
    }
    let (x, dp, byte, t2) = (
        fb.local(Ty::Agg(STR_AGG)),
        fb.local(Ty::Ptr),
        fb.local(Ty::U8),
        fb.local(Ty::Ptr),
    );
    let zero = || int(0, Ty::U64);
    fb.assign(
        join,
        x,
        Rvalue::Aggregate(STR_AGG, vec![copy_local(w), zero(), zero()]),
    );
    fb.assign(join, dp, Rvalue::Cast(copy_place(field(x, 0)), Ty::Ptr));
    fb.assign(join, byte, Rvalue::Use(copy_place(deref(dp, Ty::U8))));
    fb.assign(join, t2, Rvalue::AddrOf(Place::local(x)));
    let done = fb.call(join, Callee::Extern(kit.drop), vec![copy_local(t2)], None);
    fb.ret(done, copy_local(byte));
    kit.pb.add(fb.finish());
    assert_eq!(borrow(kit.pb.finish()), (false, 3));
}

#[test]
fn text_read_through_the_text_aggregate_is_a_byte_not_a_pointer() {
    // The byte read `*(dp as u8)` as lowering writes it: `(*dp as string text).0`.
    let mut p = program(Between::Nothing, true);
    p.aggs.push(velt_vir::vir::AggLayout {
        name: velt_vir::STR_TEXT_AGG_NAME.into(),
        size: 1,
        align: 1,
        fields: vec![(Ty::U8, 0)],
    });
    let text = AggId(p.aggs.len() as u32 - 1);
    let f = p.funcs.last_mut().expect("f");
    for s in f.blocks.iter_mut().flat_map(|b| &mut b.stmts) {
        if let Stmt::Assign(_, Rvalue::Use(Operand::Copy(pl))) = s {
            if pl.proj == [Proj::Deref(Ty::U8)] {
                pl.proj = vec![Proj::Deref(Ty::Agg(text)), Proj::Field(0)];
            }
        }
    }
    assert_eq!(borrow(p), (true, 0));
}

/// Every runtime function `velt_vir::math` says writes nothing is one a borrow survives: the
/// math operations (bit casts included), `umulh` and the SIMD reads, not the others.
#[test]
fn read_only_runtime_functions_come_from_the_effects_table() {
    let mut pb = ProgramBuilder::new();
    let bits = pb.ext("velt_rt_math_f64_bits", &[Ty::F64], Ty::U64, false);
    let from_bits = pb.ext("velt_rt_math_bits_f64", &[Ty::U64], Ty::F64, false);
    let umulh = pb.ext("velt_rt_math_umulh", &[Ty::U64, Ty::U64], Ty::U64, false);
    let eq = pb.ext("velt_simd_u8x16_load", &[Ty::Ptr], Ty::I32, false);
    let append = pb.ext("velt_rt_str_append", &[Ty::Ptr, Ty::Ptr], Ty::Unit, false);
    let rt = Runtime::find(&pb.finish());
    for id in [bits, from_bits, umulh, eq] {
        assert!(rt.read_only.contains(&id), "extern #{}", id.0);
    }
    assert!(!rt.read_only.contains(&append));
}

#[test]
fn calls_of_velt_functions_that_only_read_keep_the_borrow() {
    assert_borrowed(Between::ReadOnlyVeltCall);
    assert_borrowed(Between::ReadOnlyVeltChain);
    assert_borrowed(Between::ReadOnlyVeltRecursive);
}

#[test]
fn calls_of_velt_functions_that_may_write_or_leak_keep_the_clone() {
    assert_kept(Between::VeltCallReturningPointer);
    assert_kept(Between::VeltCallOfUnknownExtern);
    assert_kept(Between::VeltCallWritingThroughArgument);
    assert_kept(Between::VeltCallOfWriter);
    assert_kept(Between::VeltCallStoringResultThroughArgument);
    assert_kept(Between::VeltCallFillingThroughArgument);
    assert_kept(Between::VeltCallOfIndirect);
}

/// The position translation's functions (and their instances) count as `charCodeAt`'s read did,
/// except `key1`, whose result is a data word; no other module's function does.
#[test]
fn the_translation_of_positions_is_known() {
    use super::translates;
    assert!(translates(
        "_V3stdP4langP6stringP9positionsN14charCodeAtWide"
    ));
    assert!(translates(
        "_V3stdP4langP6stringP9positionsN14unitToByteWide"
    ));
    assert!(translates(
        "_V3stdP4langP6stringP9positionsN10byteToUnit_L2x1"
    ));
    assert!(!translates("_V3stdP4langP6stringP9positionsN4key1"));
    assert!(!translates("_V3stdP4langP6stringP6searchN7indexOf"));
    assert!(!translates(
        "_V3stdP4langP6stringP9positionsN14charCodeAtWideX"
    ));
    assert!(!translates("_V4scan"));
}

/// std's `slice` of non-ASCII text (the `string_slice` hook and its noinline part, and their
/// instances) is a slice to the views mode and never part of the read-only translation: it writes
/// its result through its out-pointer (#2816). Its object's entry point is the prebuilt symbol.
#[test]
fn std_s_slice_is_a_slice_not_a_translation() {
    use super::{slice_entry, slices, translates};
    for symbol in [
        "_V3stdP4langP6stringP9positionsN9sliceWide",
        "_V3stdP4langP6stringP9positionsN7cutWide",
        "_V3stdP4langP6stringP9positionsN7cutWide_L2x1",
    ] {
        assert!(slices(symbol) && !translates(symbol), "{symbol}");
    }
    assert!(!slices("_V3stdP4langP6stringP9positionsN14unitToByteWide"));
    assert!(!slices("_V3stdP4langP6stringP4trimN9sliceWide"));
    assert_eq!(slice_entry(), "velt_hook_string_slice");
}

/// `f(src, out, c)`: `t = clone(src)`, then (`dropped_on_one_path`) `if c { drop(t) }`, then
/// `*out` gets words computed from the source's, and a return. `t`'s reference ends nowhere the
/// pass can see: that is what is left of std's `strStoreWords(t, …); return t` once copy
/// propagation has written the new words straight into `*out` and `t`'s own words are dead.
fn clone_never_released(dropped_on_one_path: bool) -> Program {
    let mut kit = kit();
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr, Ty::Ptr, Ty::Bool], Ty::Unit);
    let (src, out, c) = (fb.param(0), fb.param(1), fb.param(2));
    let entry = fb.block();
    let (t, tp) = (fb.local(Ty::Agg(STR_AGG)), fb.local(Ty::Ptr));
    fb.assign(entry, tp, Rvalue::AddrOf(Place::local(t)));
    let after = fb.call(
        entry,
        Callee::Extern(kit.clone),
        vec![copy_local(src), copy_local(tp)],
        None,
    );
    let tail = if dropped_on_one_path {
        let (drop_it, tail) = (fb.block(), fb.block());
        fb.branch(after, c, drop_it, tail);
        let dropped = fb.call(
            drop_it,
            Callee::Extern(kit.drop),
            vec![copy_local(tp)],
            None,
        );
        fb.goto(dropped, tail);
        tail
    } else {
        after
    };
    let w0 = fb.local(Ty::U64);
    let first = Place {
        local: src,
        proj: vec![Proj::Deref(Ty::Agg(STR_AGG)), Proj::Field(0)],
    };
    fb.assign(tail, w0, Rvalue::Use(copy_place(first)));
    let word = |k: u64| int(i128::from(k), Ty::U64);
    fb.push(
        tail,
        Stmt::Assign(
            deref(out, Ty::Agg(STR_AGG)),
            Rvalue::Aggregate(
                STR_AGG,
                vec![copy_local(w0), word(7 << 32 | 7), word(1 << 62)],
            ),
        ),
    );
    fb.ret(tail, Operand::Const(Const::Unit, Ty::Unit));
    kit.pb.add(fb.finish());
    kit.pb.finish()
}

/// A clone whose reference reaches the return without a drop (std's `strStoreWords` moved it
/// into other words, #2196 S5b) keeps its count increment: a borrow would lose the reference.
#[test]
fn a_clone_not_released_by_a_drop_on_every_path_is_kept() {
    assert_eq!(borrow(clone_never_released(false)), (false, 1));
    assert_eq!(borrow(clone_never_released(true)), (false, 2));
}
