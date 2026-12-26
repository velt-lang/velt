//! Unit tests for the ASCII copy of a loop (`char_cursor_ascii.rs`), on a loop shaped as lowering
//! reads a unit (velt_vir `lower/strings.rs`): per form of the string, a test of its words whose
//! false edge calls `charCodeAtWide`, whose true edge reads inline. Here each form's inline read
//! answers 1 for a string of its form and 0 for one of the other form (so a copy that reads a
//! string as the wrong form sums wrong), and the call 0 (the cursor's step 1 after the first
//! read, `super`'s convention), so `f(n)` sums `n` for ASCII text, 0 for other text before the
//! pass and `n - 1` after it.

use super::*;
use crate::invariant_reads::natural_loops;
use crate::map_probe::region::{predecessors, Dominators};

/// How the loop's test differs from lowering's.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// As lowering writes it.
    Lowered,
    /// The heap form's test reads the loop's counter: not the same in every iteration.
    ReadsCounter,
    /// The heap form's test divides (by a constant, but a division may trap).
    Divides,
    /// The inline form's flag is assigned twice in the loop.
    AssignedTwice,
    /// One test, without the form's branch: `w1`'s halves equal.
    OneTest,
    /// The words read once in front of the loop, as a frozen parameter's are.
    ReadFirst,
    /// The string is the second field of a local (a `string | null`'s), its words read from there, or
    /// (`true`) through the pointer to it.
    InNullable(bool),
    /// The heap form's test reads a value of the words assigned after it in the loop, so the
    /// first iteration reads the one from in front of it.
    AssignedLater,
    /// As lowered, and the loop's exit enters another loop reading the string, at its head.
    ThenAnother,
    /// As lowered, inside an outer loop of two rounds over which the string stays the same.
    InOuterLoop,
    /// `InOuterLoop` with another string in the second round: heap text that is not ASCII.
    ChangesInOuterLoop,
}

/// The words of the four strings `f` is called with: inline or not, ASCII or not.
const WORDS: [(u64, u64, bool); 4] = [
    // An inline ASCII string: the top bit of `w2`, bit 62 clear.
    (0, 1 << 63, true),
    // Inline, not ASCII: bit 62 set.
    (0, 3 << 62, false),
    // Heap, ASCII: 5 units, 5 bytes.
    ((5 << 32) | 5, 0, true),
    // Heap, not ASCII: 4 units, 5 bytes.
    ((4 << 32) | 5, 0, false),
];

/// `f(n, w1, w2)`: the loop over `0..n` reading the string `{0, w1, w2}`.
fn program(shape: Shape, form: Form) -> Program {
    let mut pb = ProgramBuilder::new();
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
    let opt = pb.agg("opt", 32, 8, &[(Ty::U64, 0), (Ty::Agg(STR), 8)]);
    let mut f = FuncBuilder::new("f", &[Ty::I64, Ty::U64, Ty::U64], Ty::I64, Linkage::Export);
    let (n, w1, w2) = (f.param(0), f.param(1), f.param(2));
    let entry = f.block();
    let s = f.local(Ty::Agg(STR));
    let words = vec![int(0, Ty::U64), copy_local(w1), copy_local(w2)];
    f.assign(entry, s, Rvalue::Aggregate(STR, words));
    let o = f.local(Ty::Agg(opt));
    let present = vec![int(1, Ty::U64), copy_local(s)];
    f.assign(entry, o, Rvalue::Aggregate(opt, present));
    let (p, acc, i, d) = (
        f.local(Ty::Ptr),
        f.local(Ty::I64),
        f.local(Ty::I64),
        f.local(Ty::I64),
    );
    f.assign(entry, acc, Rvalue::Use(int(0, Ty::I64)));
    f.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
    let (head, body, pin, pout, fast, call, join, exit) = (
        f.block(),
        f.block(),
        f.block(),
        f.block(),
        f.block(),
        f.block(),
        f.block(),
        f.block(),
    );
    // `InOuterLoop`: the loop runs twice, inside `for (r = 0; r < 2; r++)`, from `i = 0` each time.
    let outer_latch = if matches!(shape, Shape::InOuterLoop | Shape::ChangesInOuterLoop) {
        let (ohead, ostart, olatch) = (f.block(), f.block(), f.block());
        let (r, cr) = (f.local(Ty::I64), f.local(Ty::Bool));
        f.assign(entry, r, Rvalue::Use(int(0, Ty::I64)));
        f.goto(entry, ohead);
        f.assign(ohead, cr, bin(BinOp::Lt, copy_local(r), int(2, Ty::I64)));
        f.branch(ohead, cr, ostart, exit);
        f.assign(ostart, i, Rvalue::Use(int(0, Ty::I64)));
        f.goto(ostart, head);
        f.assign(olatch, r, bin(BinOp::Add, copy_local(r), int(1, Ty::I64)));
        if shape == Shape::ChangesInOuterLoop {
            // The next round's string: 4 units in 5 bytes, on the heap (`WORDS[3]`).
            let words = vec![
                int(0, Ty::U64),
                int((4 << 32) | 5, Ty::U64),
                int(0, Ty::U64),
            ];
            f.assign(olatch, s, Rvalue::Aggregate(STR, words));
        }
        f.goto(olatch, ohead);
        Some(olatch)
    } else {
        f.goto(entry, head);
        None
    };
    let c = f.local(Ty::Bool);
    f.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    // `ThenAnother`: a second loop over `0..n`, which reads every unit with a plain call and
    // which the first one's exit enters at its head.
    let after = match shape {
        Shape::ThenAnother => {
            let (head2, body2) = (f.block(), f.block());
            let (p2, j, c2, d2) = (
                f.local(Ty::Ptr),
                f.local(Ty::I64),
                f.local(Ty::Bool),
                f.local(Ty::I64),
            );
            f.assign(entry, p2, Rvalue::AddrOf(Place::local(s)));
            f.assign(entry, j, Rvalue::Use(int(0, Ty::I64)));
            f.assign(head2, c2, bin(BinOp::Lt, copy_local(j), copy_local(n)));
            f.branch(head2, c2, body2, exit);
            let args = vec![copy_local(p2), copy_local(j)];
            let next2 = f.call(body2, read_callee.clone(), args, Some(d2));
            f.assign(next2, acc, bin(BinOp::Add, copy_local(acc), copy_local(d2)));
            f.assign(next2, j, bin(BinOp::Add, copy_local(j), int(1, Ty::I64)));
            f.goto(next2, head2);
            head2
        }
        _ => outer_latch.unwrap_or(exit),
    };
    f.branch(head, c, body, after);
    // The words, and the form's test: `w2 as i64 < 0`.
    let string = match shape {
        Shape::InNullable(_) => field(o, 1),
        _ => Place::local(s),
    };
    f.assign(body, p, Rvalue::AddrOf(string.clone()));
    // A word of the string.
    let word = |k: u32| {
        let mut at = match shape {
            Shape::InNullable(true) => deref(p, Ty::Agg(STR)),
            _ => string.clone(),
        };
        at.proj.push(Proj::Field(k));
        at
    };
    let (x1, x2, signed, inline) = (
        f.local(Ty::U64),
        f.local(Ty::U64),
        f.local(Ty::I64),
        f.local(Ty::Bool),
    );
    // Where a frozen parameter's words are read: once in front of the loop, or in it.
    let reads = if shape == Shape::ReadFirst {
        entry
    } else {
        body
    };
    f.assign(reads, x1, Rvalue::Use(copy_place(word(1))));
    f.assign(reads, x2, Rvalue::Use(copy_place(word(2))));
    // Inline: bit 62 clear. Heap: `w1`'s halves equal.
    let (t, flag, a1) = (f.local(Ty::U64), f.local(Ty::U64), f.local(Ty::Bool));
    let (units, bytes, a2) = (f.local(Ty::U64), f.local(Ty::U64), f.local(Ty::Bool));
    let late = f.local(Ty::U64);
    f.assign(entry, late, Rvalue::Use(int(0, Ty::U64)));
    let heap_test = |f: &mut FuncBuilder, at: BlockId| {
        f.assign(
            at,
            units,
            bin(BinOp::UShr, copy_local(x1), int(32, Ty::U64)),
        );
        let mask = int(0xffff_ffff, Ty::U64);
        f.assign(at, bytes, bin(BinOp::BitAnd, copy_local(x1), mask));
        // What `units` is compared with, and what it is.
        let (lhs, rhs) = (f.local(Ty::U64), f.local(Ty::U64));
        match shape {
            Shape::ReadsCounter => {
                // `bytes + (i & 0)`: the same value, but read from the counter.
                let (k, zero) = (f.local(Ty::U64), f.local(Ty::U64));
                f.assign(at, k, Rvalue::Cast(copy_local(i), Ty::U64));
                f.assign(at, zero, bin(BinOp::BitAnd, copy_local(k), int(0, Ty::U64)));
                f.assign(
                    at,
                    rhs,
                    bin(BinOp::Add, copy_local(bytes), copy_local(zero)),
                );
            }
            // Assigned at the end of the iteration: the last iteration's value (0 in the first).
            Shape::AssignedLater => f.assign(at, rhs, Rvalue::Use(copy_local(late))),
            _ => f.assign(at, rhs, Rvalue::Use(copy_local(bytes))),
        }
        match shape {
            Shape::Divides => {
                f.assign(at, lhs, bin(BinOp::Div, copy_local(units), int(1, Ty::U64)));
            }
            _ => f.assign(at, lhs, Rvalue::Use(copy_local(units))),
        }
        f.assign(at, a2, bin(BinOp::Eq, copy_local(lhs), copy_local(rhs)));
    };
    if shape == Shape::OneTest {
        heap_test(&mut f, body);
        f.branch(body, a2, fast, call);
    } else {
        f.assign(body, signed, Rvalue::Cast(copy_local(x2), Ty::I64));
        f.assign(
            body,
            inline,
            bin(BinOp::Lt, copy_local(signed), int(0, Ty::I64)),
        );
        f.branch(body, inline, pin, pout);
        f.assign(pin, t, bin(BinOp::UShr, copy_local(x2), int(56, Ty::U64)));
        if shape == Shape::AssignedTwice {
            f.assign(pin, t, bin(BinOp::UShr, copy_local(x2), int(56, Ty::U64)));
        }
        f.assign(
            pin,
            flag,
            bin(BinOp::BitAnd, copy_local(t), int(64, Ty::U64)),
        );
        f.assign(pin, a1, bin(BinOp::Eq, copy_local(flag), int(0, Ty::U64)));
        // The inline form's read: 1 - (w1 & 1), which is 1 for an inline string (w1 is 0).
        let fast_inline = f.block();
        let (low, one_less) = (f.local(Ty::U64), f.local(Ty::U64));
        let w1_low = bin(BinOp::BitAnd, copy_local(x1), int(1, Ty::U64));
        f.assign(fast_inline, low, w1_low);
        let not_low = bin(BinOp::Sub, int(1, Ty::U64), copy_local(low));
        f.assign(fast_inline, one_less, not_low);
        f.assign(fast_inline, d, Rvalue::Cast(copy_local(one_less), Ty::I64));
        f.goto(fast_inline, join);
        f.branch(pin, a1, fast_inline, call);
        heap_test(&mut f, pout);
        f.branch(pout, a2, fast, call);
    }
    // The heap form's read: `units & 1`, which is 1 for the heap ASCII string (5 units). A string
    // read as the other form reads 0.
    let (units_hi, odd) = (f.local(Ty::U64), f.local(Ty::U64));
    f.assign(
        fast,
        units_hi,
        bin(BinOp::UShr, copy_local(x1), int(32, Ty::U64)),
    );
    let units_odd = bin(BinOp::BitAnd, copy_local(units_hi), int(1, Ty::U64));
    f.assign(fast, odd, units_odd);
    f.assign(fast, d, Rvalue::Cast(copy_local(odd), Ty::I64));
    f.goto(fast, join);
    let next = f.call(
        call,
        read_callee,
        vec![copy_local(p), copy_local(i)],
        Some(d),
    );
    f.goto(next, join);
    f.assign(join, acc, bin(BinOp::Add, copy_local(acc), copy_local(d)));
    if shape == Shape::AssignedLater {
        let mask = int(0xffff_ffff, Ty::U64);
        f.assign(join, late, bin(BinOp::BitAnd, copy_local(x1), mask));
    }
    f.assign(join, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    f.goto(join, head);
    f.ret(exit, copy_local(acc));
    pb.add(f.finish());
    let p = pb.finish();
    assert_valid(&p);
    p
}

/// `program(shape, form)` after the pass, and whether it changed `f`.
fn run_pass(shape: Shape, form: Form) -> (Program, bool) {
    let mut q = program(shape, form);
    let cursor = Cursor::find(&mut q).expect("charCodeAtWide is in the program");
    let aggs = q.aggs.clone();
    let f = q.funcs.iter().position(|f| f.symbol == "f").unwrap();
    let changed = run(&aggs, &cursor, &mut q.funcs[f]);
    crate::simplify_cfg::run(&mut q.funcs[f]);
    assert_valid(&q);
    (q, changed)
}

/// `f`'s loops, and its calls of `charCodeAtWide` or `charCodeAtFrom`.
fn shape_of(q: &Program) -> (usize, usize) {
    let f = q.funcs.iter().find(|f| f.symbol == "f").unwrap();
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let loops = natural_loops(f, &preds, &doms).expect("reducible").len();
    let calls = (f.blocks.iter())
        .filter(|b| matches!(b.term, Terminator::Call { .. }))
        .count();
    (loops, calls)
}

/// The branches inside `f`'s loops on the string's form (`signed < 0`, `signed` a cast of the
/// words): the original loop's, as the copies branch on it nowhere.
fn form_branches_in_loops(q: &Program) -> usize {
    let f = q.funcs.iter().find(|f| f.symbol == "f").unwrap();
    let preds = predecessors(f);
    let doms = Dominators::new(f, &preds);
    let loops = natural_loops(f, &preds, &doms).expect("reducible");
    let assigned = |l: Local| {
        (f.blocks.iter().flat_map(|b| &b.stmts)).find_map(|s| match s {
            Stmt::Assign(p, rv) if p.local == l && p.proj.is_empty() => Some(rv),
            _ => None,
        })
    };
    let is_form = |l: Local| match assigned(l) {
        Some(Rvalue::Binary(BinOp::Lt, Operand::Copy(a), Operand::Const(..))) => {
            matches!(assigned(a.local), Some(Rvalue::Cast(..)))
        }
        _ => false,
    };
    let in_loop = |b: usize| loops.iter().any(|lp| lp.body.get(b) == Some(&true));
    (f.blocks.iter().enumerate())
        .filter(|&(b, block)| {
            in_loop(b)
                && matches!(&block.term, Terminator::Branch { cond: Operand::Copy(c), .. }
                    if c.proj.is_empty() && is_form(c.local))
        })
        .count()
}

fn sum(q: &Program, n: u64, w1: u64, w2: u64) -> i64 {
    let mut interp = Interp::new(q, TestHost);
    interp.call_symbol("f", &[n, w1, w2]).expect("f runs") as i64
}

/// Every string, ASCII or not, sums what it should after the pass.
fn sums_right(q: &Program, shape: Shape, what: &str) {
    for (w1, w2, ascii) in WORDS {
        if shape == Shape::OneTest && w2 != 0 {
            continue; // no form to tell the inline strings by
        }
        let want = if ascii { 6 } else { 5 };
        assert_eq!(sum(q, 6, w1, w2), want, "{what}: w1 {w1:#x} w2 {w2:#x}");
        assert_eq!(sum(q, 0, w1, w2), 0, "{what}: no iterations, w2 {w2:#x}");
    }
}

#[test]
fn a_loop_over_ascii_text_runs_a_copy_without_the_call() {
    for form in FORMS {
        for shape in [
            Shape::Lowered,
            Shape::OneTest,
            Shape::ReadFirst,
            Shape::InNullable(false),
            Shape::InNullable(true),
        ] {
            let p = program(shape, form);
            assert_eq!(shape_of(&p), (1, 1), "{shape:?} {form:?} before");
            let (q, changed) = run_pass(shape, form);
            assert!(changed, "{shape:?} {form:?}");
            // The original loop with its cursor, and a copy per form (one with no form's
            // branch), which call nothing and branch on the form nowhere.
            let copies = if shape == Shape::OneTest { 1 } else { 2 };
            assert_eq!(shape_of(&q), (1 + copies, 1), "{shape:?} {form:?}");
            let form_branches = if shape == Shape::OneTest { 0 } else { 1 };
            assert_eq!(
                form_branches_in_loops(&q),
                form_branches,
                "{shape:?} {form:?}"
            );
            sums_right(&q, shape, &format!("{shape:?} {form:?}"));
        }
    }
}

#[test]
fn a_test_that_may_differ_between_iterations_is_not_copied() {
    for form in FORMS {
        for shape in [Shape::ReadsCounter, Shape::Divides, Shape::AssignedTwice] {
            let (q, changed) = run_pass(shape, form);
            assert!(changed, "{shape:?} {form:?}: the cursor still");
            assert_eq!(shape_of(&q), (1, 1), "{shape:?} {form:?}");
            sums_right(&q, shape, &format!("{shape:?} {form:?}"));
        }
    }
}

#[test]
fn a_test_reading_a_value_assigned_after_it_is_not_copied() {
    for form in FORMS {
        let (q, changed) = run_pass(Shape::AssignedLater, form);
        assert!(changed, "{form:?}: the cursor still");
        assert_eq!(shape_of(&q), (1, 1), "{form:?}");
        // The heap ASCII string's first read goes to the call, which steps from nothing (0).
        assert_eq!(sum(&q, 6, (5 << 32) | 5, 0), 5, "{form:?}");
    }
}

#[test]
fn a_copy_entering_another_loop_goes_through_its_cursor_start() {
    // The second loop's cursor starts in the block in front of it; the first loop's copy, made
    // after that block, enters it there too (else its unit and position are read unassigned,
    // which `run_pass`'s validation reports).
    for form in FORMS {
        let (q, changed) = run_pass(Shape::ThenAnother, form);
        assert!(changed, "{form:?}");
        // The first loop, its copies, and the second loop with its cursor.
        assert_eq!(shape_of(&q), (4, 2), "{form:?}");
        assert_eq!(form_branches_in_loops(&q), 1, "{form:?}");
        for (w1, w2, ascii) in WORDS {
            let first = if ascii { 6 } else { 5 };
            assert_eq!(
                sum(&q, 6, w1, w2),
                first + 5,
                "{form:?}: w1 {w1:#x} w2 {w2:#x}"
            );
            assert_eq!(sum(&q, 0, w1, w2), 0, "{form:?}: no iterations");
        }
    }
}

#[test]
fn a_loop_in_a_nest_is_copied_with_the_whole_nest() {
    // The test runs once in front of the outer loop, and the original nest is left as it was.
    for form in FORMS {
        let (q, changed) = run_pass(Shape::InOuterLoop, form);
        assert!(changed, "{form:?}");
        // The original nest (two loops) and its copies (two each), without the call.
        assert_eq!(shape_of(&q), (6, 1), "{form:?}");
        assert_eq!(form_branches_in_loops(&q), 1, "{form:?}");
        for (w1, w2, ascii) in WORDS {
            // Each round reads 6 units; the cursor starts over in each round (5 steps).
            let want = if ascii { 12 } else { 10 };
            assert_eq!(sum(&q, 6, w1, w2), want, "{form:?}: w1 {w1:#x} w2 {w2:#x}");
            assert_eq!(sum(&q, 0, w1, w2), 0, "{form:?}: no iterations");
        }
    }
}

#[test]
fn a_nest_whose_string_changes_between_rounds_is_copied_inside_it() {
    // The second round reads another string: a test made once in front of the outer loop would
    // send it to the copy made for the first one. The inner loop is copied instead, its test made
    // in front of it in every round.
    for form in FORMS {
        let (q, changed) = run_pass(Shape::ChangesInOuterLoop, form);
        assert!(changed, "{form:?}");
        // The outer loop, the inner one with its cursor, and the inner one's copies; the outer
        // loop also holds the test in front of them, which branches on the form.
        assert_eq!(shape_of(&q), (4, 1), "{form:?}");
        assert_eq!(form_branches_in_loops(&q), 2, "{form:?}");
        for (w1, w2, ascii) in WORDS {
            // The first round reads the string given; the second, text that is not ASCII (5).
            let want = if ascii { 11 } else { 10 };
            assert_eq!(sum(&q, 6, w1, w2), want, "{form:?}: w1 {w1:#x} w2 {w2:#x}");
            assert_eq!(sum(&q, 0, w1, w2), 0, "{form:?}: no iterations");
        }
    }
}
