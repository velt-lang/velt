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
    /// The calls in the arm that counts down.
    down_calls: usize,
    /// The arm that frees goes back to the test.
    loops: bool,
    /// The count less one is stored in another word than the one read.
    elsewhere: bool,
    /// A tracked object's: the count is the low bits of the word, which is stored first.
    tracked: bool,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            one: 1,
            op: BinOp::Eq,
            less: 1,
            calls: MIN_CALLS,
            store: false,
            down_calls: 0,
            loops: false,
            elsewhere: false,
            tracked: false,
        }
    }
}

/// `p = *slot; at = p - 8; n = *at; if n == 1 { free(p); … } else { *at = n - 1 }`; `tracked`:
/// `m = n - 1; if (m & BITS) == 0 { free(p); … } else { *at = m; … }`.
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
    if s.tracked {
        let k = fb.local(Ty::U64);
        fb.assign(
            entry,
            m,
            bin(BinOp::Sub, copy_local(n), int(s.less, Ty::U64)),
        );
        let bits = int((1 << 34) - 1, Ty::U64);
        fb.assign(entry, k, bin(BinOp::BitAnd, copy_local(m), bits));
        fb.assign(
            entry,
            one,
            bin(s.op, copy_local(k), int(s.one - 1, Ty::U64)),
        );
    } else {
        fb.assign(entry, one, bin(s.op, copy_local(n), int(s.one, Ty::U64)));
    }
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
    let to = if s.elsewhere {
        deref(p, Ty::U64)
    } else {
        count()
    };
    let calls = |fb: &mut FuncBuilder, mut b| {
        for _ in 0..s.down_calls {
            b = fb.call(b, Callee::Extern(free), vec![copy_local(p)], None);
        }
        b
    };
    if !s.tracked {
        b = calls(&mut fb, b);
        fb.assign(b, m, bin(BinOp::Sub, copy_local(n), int(s.less, Ty::U64)));
    }
    fb.push(b, Stmt::Assign(to, Rvalue::Use(copy_local(m))));
    if s.tracked {
        b = calls(&mut fb, b);
    }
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
    let calls = (to_last.count(), count_calls(f));
    assert_eq!(calls, (1, 1 + s.down_calls), "one call of it");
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
fn a_tracked_object_s_glue_frees_in_a_function_of_its_own() {
    let tracked = || Shape {
        tracked: true,
        ..Shape::default()
    };
    assert!(splits(&tracked()));
    assert!(splits(&Shape {
        op: BinOp::Ne,
        down_calls: 1,
        ..tracked()
    }));
    let shapes = [
        Shape {
            one: 2,
            ..tracked()
        },
        Shape {
            less: 2,
            ..tracked()
        },
        Shape {
            down_calls: 2,
            ..tracked()
        },
        Shape {
            elsewhere: true,
            ..tracked()
        },
        Shape {
            loops: true,
            ..tracked()
        },
    ];
    for (i, s) in shapes.iter().enumerate() {
        assert!(!splits(s), "shape {i}");
    }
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
            down_calls: 1,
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
