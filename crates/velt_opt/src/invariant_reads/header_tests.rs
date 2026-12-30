//! Unit tests for taking an array header's words out of a loop that tests them, on hand-built VIR:
//! whether the array is empty or a view (`velt_vir` array_view.rs).

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{AggId, BinOp, Const, Program};

/// What the loop's body asks before it reads the header and the object.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Test {
    /// `(*p).len != 0`: is there an element?
    Length,
    /// `((*p).data as u64 & 1) == 0`: is it no view?
    View,
    /// `(*q).0 == 1`: an object's own word, as a type test reads it.
    Object,
    /// `(*p).len & (*q).0`: a word of each.
    Both,
}

/// `main(some)`: an array header `h` of length `2 * some` (`p = &h`) and an object `o` (`q = &o`, or
/// null where `some` is 0), and `for i < 4 { if test { s += (*p).cap + (*q).1 } }`. Returns `s`, and
/// the two layouts.
fn program(test: Test) -> (Program, AggId, AggId) {
    let mut pb = ProgramBuilder::new();
    let (u, ptr) = (Ty::U64, Ty::Ptr);
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(ptr, 0), (u, 8), (u, 16)],
    );
    let obj = pb.agg("Item object", 16, 8, &[(u, 0), (u, 8)]);
    let at = |local, agg, f| Place {
        local,
        proj: [Proj::Deref(Ty::Agg(agg)), Proj::Field(f)].into(),
    };
    let mut fb = FuncBuilder::export("main", &[u], u);
    let some = fb.param(0);
    let (h, o) = (fb.local(Ty::Agg(hdr)), fb.local(Ty::Agg(obj)));
    let [p, q] = [(); 2].map(|_| fb.local(ptr));
    let [i, s, len, word, sum] = [(); 5].map(|_| fb.local(u));
    let [more, any, yes] = [(); 3].map(|_| fb.local(Ty::Bool));
    let [b0, null, set, start, head, body, add, latch, exit] = [(); 9].map(|_| fb.block());
    let zero = |t| Operand::Const(Const::int(0), t);

    // (The data pointer is 1, a view's, where there is no element.)
    fb.assign(b0, len, bin(BinOp::Mul, copy_local(some), int(2, u)));
    let odd = bin(BinOp::BitXor, copy_local(some), int(1, u));
    fb.assign(b0, word, odd);
    fb.push(
        b0,
        Stmt::Assign(field(h, 0), Rvalue::Cast(copy_local(word), ptr)),
    );
    fb.push(b0, Stmt::Assign(field(h, 1), Rvalue::Use(copy_local(len))));
    fb.push(b0, Stmt::Assign(field(h, 2), Rvalue::Use(int(5, u))));
    fb.assign(b0, p, Rvalue::AddrOf(Place::local(h)));
    fb.push(b0, Stmt::Assign(field(o, 0), Rvalue::Use(int(1, u))));
    fb.push(b0, Stmt::Assign(field(o, 1), Rvalue::Use(int(9, u))));
    fb.assign(b0, any, bin(BinOp::Ne, copy_local(some), zero(u)));
    fb.branch(b0, any, set, null);
    fb.assign(null, q, Rvalue::Use(zero(ptr)));
    fb.goto(null, start);
    fb.assign(set, q, Rvalue::AddrOf(Place::local(o)));
    fb.goto(set, start);
    fb.assign(start, i, Rvalue::Use(zero(u)));
    fb.assign(start, s, Rvalue::Use(zero(u)));
    fb.goto(start, head);

    fb.assign(head, more, bin(BinOp::Lt, copy_local(i), int(4, u)));
    fb.branch(head, more, body, exit);
    let (length, first) = (copy_place(at(p, hdr, 1)), copy_place(at(q, obj, 0)));
    let asked = fb.local(u);
    let (value, op, with) = match test {
        Test::Length => (Rvalue::Use(length), BinOp::Ne, 0),
        Test::Object => (Rvalue::Use(first), BinOp::Eq, 1),
        Test::Both => (bin(BinOp::BitAnd, length, first), BinOp::Eq, 0),
        Test::View => {
            let data = fb.local(u);
            let word = copy_place(at(p, hdr, 0));
            fb.assign(body, data, Rvalue::Cast(word, u));
            (
                bin(BinOp::BitAnd, copy_local(data), int(1, u)),
                BinOp::Eq,
                0,
            )
        }
    };
    fb.assign(body, asked, value);
    fb.assign(body, yes, bin(op, copy_local(asked), int(with, u)));
    fb.branch(body, yes, add, latch);
    let both = bin(
        BinOp::Add,
        copy_place(at(p, hdr, 2)),
        copy_place(at(q, obj, 1)),
    );
    fb.assign(add, sum, both);
    fb.assign(add, s, bin(BinOp::Add, copy_local(s), copy_local(sum)));
    fb.goto(add, latch);
    fb.assign(latch, i, bin(BinOp::Add, copy_local(i), int(1, u)));
    fb.goto(latch, head);
    fb.ret(exit, copy_local(s));
    pb.add(fb.finish());
    (pb.finish(), hdr, obj)
}

/// The words of layout `agg` that the loop's blocks read through a pointer, by field.
fn read_in_loop(f: &Function, agg: AggId) -> Vec<u32> {
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let (loops, _) = loops_of(f, &preds, &doms);
    let mut found = vec![];
    for (bi, b) in f.blocks.iter().enumerate() {
        let mut note = |op: &Operand| {
            if let Operand::Copy(p) = op {
                if let [Proj::Deref(Ty::Agg(a)), Proj::Field(n)] = p.proj[..] {
                    if a == agg {
                        found.push(n);
                    }
                }
            }
        };
        if loops.iter().any(|lp| lp.body[bi]) {
            b.stmts.iter().for_each(|s| stmt_operands(s, &mut note));
            term_operands(&b.term, &mut note);
        }
    }
    found.sort_unstable();
    found
}

/// What the loop still reads of the header and of the object once the pass has run. Where the
/// program reads the object it is there, with and without the pass.
fn left(test: Test) -> (Vec<u32>, Vec<u32>) {
    let (before, hdr, obj) = program(test);
    let mut after = before.clone();
    let (aggs, externs) = (after.aggs.clone(), after.externs.clone());
    run(&aggs, &Kinds::of(&aggs, &externs), &mut after.funcs[0]);
    assert_valid(&after);
    let main =
        |p: &Program, some| Interp::new(p, RecordingHost::default()).call_symbol("main", &[some]);
    assert_eq!(main(&after, 1), main(&before, 1), "{test:?}");
    if matches!(test, Test::Length | Test::View) {
        assert_eq!(main(&before, 0), Ok(0), "{test:?}");
        assert_eq!(
            main(&after, 0),
            Ok(0),
            "{test:?}: read an object that is not there"
        );
    }
    (
        read_in_loop(&after.funcs[0], hdr),
        read_in_loop(&after.funcs[0], obj),
    )
}

#[test]
fn a_header_s_words_leave_a_loop_that_tests_them_and_an_object_s_stay() {
    assert_eq!(left(Test::Length), (vec![], vec![1]));
    assert_eq!(left(Test::View), (vec![], vec![1]));
}

#[test]
fn a_test_of_an_object_s_word_keeps_the_header_s_too() {
    assert_eq!(left(Test::Object), (vec![2], vec![0, 1]));
    assert_eq!(left(Test::Both), (vec![1, 2], vec![0, 1]));
}
