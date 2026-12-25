//! Unit tests for splitting the arm that frees off a glue that counts down.

use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::Proj;

/// A glue `drop(slot)`, varied by its fields.
struct Shape {
    /// The count that means the last reference.
    one: i128,
    /// `Eq`: the first arm frees; `Ne`: the second.
    op: BinOp,
    /// What the other arm takes off the count.
    less: i128,
    /// Calls in the arm that frees.
    calls: usize,
    /// A store before the test.
    store: bool,
    /// A call in the arm that counts down.
    down_calls: bool,
    /// The arm that frees goes back to the test.
    loops: bool,
    /// The count less one is stored in another word than the one read.
    elsewhere: bool,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            one: 1,
            op: BinOp::Eq,
            less: 1,
            calls: MIN_CALLS,
            store: false,
            down_calls: false,
            loops: false,
            elsewhere: false,
        }
    }
}

/// `p = *slot; at = p - 8; n = *at; if n == 1 { free(p); … } else { *at = n - 1 }`.
fn program(s: &Shape) -> (Program, usize) {
    let mut pb = ProgramBuilder::new();
    let free = pb.ext("velt_heap_free", &[Ty::Ptr], Ty::Unit, false);
    let mut fb = FuncBuilder::internal("drop", &[Ty::Ptr], Ty::Unit);
    let (p, at, n) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr), fb.local(Ty::U64));
    let (one, m) = (fb.local(Ty::Bool), fb.local(Ty::U64));
    let (entry, last, down, done) = (fb.block(), fb.block(), fb.block(), fb.block());
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let count = || deref(at, Ty::U64);
    if s.store {
        let zero = Rvalue::Use(int(0, Ty::Ptr));
        fb.push(entry, Stmt::Assign(deref(fb.param(0), Ty::Ptr), zero));
    }
    let slot = copy_place(deref(fb.param(0), Ty::Ptr));
    fb.assign(entry, p, Rvalue::Use(slot));
    fb.assign(
        entry,
        at,
        bin(BinOp::PtrAdd, copy_local(p), int(-8, Ty::I64)),
    );
    fb.assign(entry, n, Rvalue::Use(copy_place(count())));
    fb.assign(entry, one, bin(s.op, copy_local(n), int(s.one, Ty::U64)));
    match s.op {
        BinOp::Eq => fb.branch(entry, one, last, down),
        _ => fb.branch(entry, one, down, last),
    }
    let mut b = last;
    for _ in 0..s.calls {
        b = fb.call(b, Callee::Extern(free), vec![copy_local(p)], None);
    }
    fb.goto(b, if s.loops { entry } else { done });
    let mut b = down;
    if s.down_calls {
        b = fb.call(b, Callee::Extern(free), vec![copy_local(p)], None);
    }
    fb.assign(b, m, bin(BinOp::Sub, copy_local(n), int(s.less, Ty::U64)));
    let to = if s.elsewhere {
        deref(p, Ty::U64)
    } else {
        count()
    };
    fb.push(b, Stmt::Assign(to, Rvalue::Use(copy_local(m))));
    fb.goto(b, done);
    fb.ret(done, unit());
    let drop = pb.add(fb.finish());
    (pb.finish(), drop.0 as usize)
}

/// Runs the pass; whether it split `drop`, checking what is left of it and the clone.
fn splits(s: &Shape) -> bool {
    let (mut p, drop) = program(s);
    let before = format!("{:?}", p.funcs[drop]);
    let changed = run(&mut p);
    assert_valid(&p);
    if !changed {
        assert_eq!(p.funcs.len(), 1);
        assert_eq!(format!("{:?}", p.funcs[drop]), before, "left as it was");
        return false;
    }
    let last = p.funcs.iter().position(|g| g.symbol == "drop$last");
    let last = last.expect("the arm that frees is a function");
    let f = &p.funcs[drop];
    let to_last = f.blocks.iter().filter(|b| {
        matches!(&b.term, Terminator::Call { callee: Callee::Func(d), args, .. }
            if d.0 as usize == last && *args == [copy_local(Local(0))])
    });
    assert_eq!((to_last.count(), count_calls(f)), (1, 1), "one call, of it");
    let stores = |g: &Function| {
        (g.blocks.iter().flat_map(|b| &b.stmts))
            .filter(|s| matches!(s, Stmt::Assign(p, _) if matches!(p.proj[..], [Proj::Deref(_)])))
            .count()
    };
    let g = &p.funcs[last];
    assert_eq!((stores(f), stores(g)), (1, 0), "only `drop` counts down");
    assert_eq!(count_calls(g), s.calls);
    // Copied to every call, what is left of `drop` makes a large program larger.
    assert_eq!((f.inline, g.inline), (Inline::Never, Inline::Never));
    true
}

#[test]
fn a_glue_that_counts_down_frees_in_a_function_of_its_own() {
    assert!(splits(&Shape::default()));
    assert!(splits(&Shape {
        op: BinOp::Ne,
        ..Shape::default()
    }));
}

#[test]
fn a_small_glue_stays_whole() {
    assert!(!splits(&Shape {
        calls: MIN_CALLS - 1,
        ..Shape::default()
    }));
}

#[test]
fn what_does_not_only_count_down_stays_whole() {
    let shapes = [
        Shape {
            one: 2,
            ..Shape::default()
        },
        Shape {
            less: 2,
            ..Shape::default()
        },
        // The clone would store again.
        Shape {
            store: true,
            ..Shape::default()
        },
        // A candidate for the cycle collector is noted there.
        Shape {
            down_calls: true,
            ..Shape::default()
        },
        // The word read keeps its count.
        Shape {
            elsewhere: true,
            ..Shape::default()
        },
        // The clone has no test to leave the loop by.
        Shape {
            loops: true,
            ..Shape::default()
        },
    ];
    for (i, s) in shapes.iter().enumerate() {
        assert!(!splits(s), "shape {i}");
    }
}

#[test]
fn a_program_optimized_again_keeps_the_one_clone() {
    let (mut p, _) = program(&Shape::default());
    assert!(run(&mut p));
    let n = p.funcs.len();
    assert!(!run(&mut p));
    assert_eq!(p.funcs.len(), n);
}
