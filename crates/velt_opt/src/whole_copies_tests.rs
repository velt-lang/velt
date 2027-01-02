//! Unit tests for `whole_copies` on hand-built VIR: `strClone`'s shape, and what isn't a copy.

use super::*;
use velt_vir::vir::{BasicBlock, BlockId, Const, Linkage, LocalDecl, ParamAttrs, Terminator};

const TEXT: AggId = AggId(0);

fn aggs() -> Vec<AggLayout> {
    let words = vec![(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)];
    vec![AggLayout {
        name: "text".into(),
        size: 24,
        align: 8,
        fields: words,
    }]
}

fn at(l: u32, k: Option<u32>) -> Place {
    let mut proj = vec![Proj::Deref(Ty::Agg(TEXT))];
    proj.extend(k.map(Proj::Field));
    Place {
        local: Local(l),
        proj: proj.into(),
    }
}

/// `f(p, out)`: `_2` and `_3` are the words 0 and `third` of `*p`, read before a branch, and after
/// it `*out` is built from them and word 1, read there.
fn clone_of(third: u32, attrs: ParamAttrs) -> Function {
    let mut f = Function::new(
        "f".into(),
        vec![Ty::Ptr, Ty::Ptr],
        Ty::Unit,
        Linkage::Internal,
    );
    f.param_attrs = vec![attrs, ParamAttrs::default()];
    for _ in 0..3 {
        f.locals.push(LocalDecl::new(Ty::U64, None));
    }
    let read = |to: u32, k: u32| {
        let from = Operand::Copy(at(0, Some(k)));
        Stmt::Assign(Place::local(Local(to)), Rvalue::Use(from))
    };
    let whole = |l: u32| Operand::Copy(Place::local(Local(l)));
    f.blocks = vec![
        BasicBlock {
            stmts: vec![read(2, 0), read(3, third)],
            term: Terminator::Goto(BlockId(1)),
        },
        BasicBlock {
            stmts: vec![
                read(4, 1),
                Stmt::Assign(
                    at(1, None),
                    Rvalue::Aggregate(TEXT, vec![whole(2), whole(4), whole(3)]),
                ),
            ],
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        },
    ];
    f
}

fn frozen() -> ParamAttrs {
    ParamAttrs {
        frozen: true,
        dereferenceable: 24,
        ..ParamAttrs::default()
    }
}

/// What is stored in `*out`.
fn stored(f: &Function) -> &Rvalue {
    match f.blocks[1].stmts.last() {
        Some(Stmt::Assign(_, rv)) => rv,
        s => panic!("no store: {s:?}"),
    }
}

#[test]
fn every_field_of_a_frozen_param_is_copied_whole() {
    let mut f = clone_of(2, frozen());
    assert!(run(&aggs(), &mut f));
    assert_eq!(*stored(&f), Rvalue::Use(Operand::Copy(at(0, None))));
    assert!(!run(&aggs(), &mut f));
}

#[test]
fn what_may_change_or_is_no_copy_stays() {
    // Nothing says that the pointee stays as it was read.
    assert!(!run(&aggs(), &mut clone_of(2, ParamAttrs::default())));
    // The first word twice.
    assert!(!run(&aggs(), &mut clone_of(0, frozen())));
    // A word that is changed after it was read.
    let mut f = clone_of(2, frozen());
    let one = Operand::Const(Const::int(1), Ty::U64);
    let set = Stmt::Assign(Place::local(Local(2)), Rvalue::Use(one));
    f.blocks[1].stmts.insert(0, set);
    assert!(!run(&aggs(), &mut f));
    // Fewer bytes behind the pointer than the struct has.
    let short = ParamAttrs {
        dereferenceable: 16,
        ..frozen()
    };
    assert!(!run(&aggs(), &mut clone_of(2, short)));
}
