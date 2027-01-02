use super::*;
use crate::hir::{DefId, Expr, ExprKind, GlobalDef, Lit};
use velt_common::Span;

#[test]
fn a_new_key_is_between_those_around_it() {
    let apart = ModuleState::APART;
    let given = |of: &[Option<u32>]| between(of.iter().copied(), &[6].into_iter().collect());
    assert_eq!(given(&[Some(4), Some(9)]), Some(vec![4, 9]));
    assert_eq!(given(&[None, Some(8), Some(9)]), Some(vec![4, 8, 9]));
    assert_eq!(
        given(&[Some(1), None, None, Some(11), None]),
        Some(vec![1, 5, 8, 11, 12 + apart])
    );
    // (6 is taken.)
    assert_eq!(given(&[Some(0), None, Some(11)]), Some(vec![0, 7, 11]));
    for none in [
        &[Some(9), Some(4)][..],
        &[Some(4), None, Some(5)],
        &[Some(4), None, Some(3)],
        &[Some(u32::MAX - 2), None],
        &[Some(4), None, Some(8)],
    ] {
        assert_eq!(given(none), None, "{none:?}");
    }
}

/// A program whose module state has a slot of type `ty` for each of `names`, the last of a process' module.
fn program(names: &[&str], ty: TyKind) -> Program {
    let mut p = Program::default();
    p.types.intern(TyKind::Unit);
    let ty = p.types.intern(ty);
    for n in names {
        p.defs.push(Def::Global(GlobalDef {
            name: n.to_string(),
            ty,
            init: Expr {
                kind: ExprKind::Lit(Lit::Bool(true)),
                ty,
                span: Span::DUMMY,
            },
            span: Span::DUMMY,
            is_slot: true,
            c_const: None,
            c_global: None,
            weak: false,
        }));
    }
    let n = names.len() as u32;
    p.module_state = Some(ModuleState {
        ty: p.types.intern(TyKind::Tuple(vec![ty; names.len()])),
        slots: (0..n).map(DefId).collect(),
        keys: vec![],
        gone: vec![],
        deferred: n,
        process: vec![n - 1],
        fns: vec![],
    });
    p
}

/// `names` after `before`: the names then, the places and keys in the order of initialization, and the places that
/// are gone.
fn after(before: &SlotNames, names: &[&str]) -> (SlotNames, Vec<(u32, u32)>, Vec<u32>) {
    let mut p = program(names, TyKind::Bool);
    let now = before.place(&mut p);
    let m = p.module_state.as_ref().expect("module state");
    let order: Vec<(u32, u32)> = (m.in_order().into_iter())
        .map(|i| (i, m.key(i, true)))
        .collect();
    for (&(i, _), name) in order.iter().zip(names) {
        assert_eq!(super::name(&p, m, i), **name);
    }
    assert_eq!(order.len(), names.len());
    assert!(order.is_sorted_by(|a, b| a.1 < b.1));
    assert_eq!(tys(&p, m).len(), m.slots.len());
    assert_eq!(m.process, [order[order.len() - 1].0]);
    // What another process reads of them is the same.
    let mut out = vec![];
    now.write(&mut out);
    assert_eq!(SlotNames::read(&mut Chunks(&out)).as_ref(), Some(&now));
    (now, order, m.gone.clone())
}

#[test]
fn a_slot_keeps_its_place_and_key() {
    let apart = ModuleState::APART;
    let (first, order, _) = after(&SlotNames::default(), &["a", "b"]);
    assert_eq!(order, [(0, apart), (1, 2 * apart)]);
    // One more in front of `b`.
    let (more, order, gone) = after(&first, &["a", "c", "b"]);
    assert_eq!(order[0], (0, apart));
    assert_eq!(order[1].0, 2);
    assert_eq!(order[2], (1, 2 * apart));
    assert!(gone.is_empty());
    // `a` goes: its place stays, and when it comes back it has another.
    let (less, order, gone) = after(&more, &["c", "b"]);
    assert_eq!(order.iter().map(|o| o.0).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(gone, [0]);
    let (_, order, gone) = after(&less, &["a", "c", "b"]);
    assert_eq!(order.iter().map(|o| o.0).collect::<Vec<_>>(), [3, 2, 1]);
    assert_ne!(order[0].1, apart);
    assert_eq!(gone, [0]);
    // Another order: they start anew.
    let (_, order, gone) = after(&more, &["b", "a"]);
    assert_eq!(order, [(0, apart), (1, 2 * apart)]);
    assert!(gone.is_empty());
}

/// A place of which it isn't known how large it is without its type doesn't stay without its variable.
#[test]
fn a_place_that_cant_stay_has_them_start_anew() {
    let object = || TyKind::Tuple(vec![]);
    let first = SlotNames::default().place(&mut program(&["a", "b"], object()));
    let mut less = program(&["b"], object());
    first.place(&mut less);
    assert!(less.module_state.is_some_and(|m| m.keys.is_empty()));
    let mut more = program(&["a", "b", "c"], object());
    first.place(&mut more);
    assert!(more.module_state.is_some_and(|m| m.keys.len() == 3));
}
