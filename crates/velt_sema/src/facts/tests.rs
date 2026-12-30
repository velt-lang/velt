//! The numbers of names and types, and the look a save takes at the record.

use velt_common::{FileId, Span};

use super::{Known, Names, Record};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, EnumInfo};
use crate::hir::{DefId, TyId, TyKind};
use crate::interface::Named;

/// A context with an enum of each of `names`, and the types of the first two as arrays.
fn program(names: &[&str]) -> (Ctx<'static>, [TyId; 2]) {
    let mut cx = Ctx::new(&[], 0);
    for name in names {
        cx.info.push(DefInfo::Enum(Box::new(EnumInfo {
            name: name.to_string(),
            qual_name: name.to_string(),
            span: Span::new(FileId(0), 0, 0),
            generics: Default::default(),
            variants: vec![],
            is_union: false,
            decl: None,
        })));
    }
    let types = [0, 1].map(|i| {
        let t = cx.ty.intern(TyKind::Adt(DefId(i), vec![]));
        cx.ty.intern(TyKind::Array(t))
    });
    (cx, types)
}

#[test]
fn a_type_has_its_number_by_its_names_wherever_they_stand() {
    let (one, [a, b]) = program(&["A", "B"]);
    let (other, [b2, a2]) = program(&["B", "A"]);
    let (mut k, mut k2) = (Known::default(), Known::default());
    let (mut n, mut n2) = (Names::new(&one, &mut k), Names::new(&other, &mut k2));
    assert_eq!([n.ty(a), n.ty(b)], [n2.ty(a2), n2.ty(b2)]);
    assert_ne!(n.ty(a), n.ty(b));
}

#[test]
fn definitions_of_one_name_are_told_apart_and_counted() {
    let (cx, [a, b]) = program(&["Row", "Row", "Cell"]);
    let mut kept = Known::default();
    let first = Names::new(&cx, &mut kept).ty(a);
    // The second comes in a save: the kept check's numbers stay as they are.
    let mut known = Known::over(kept.into());
    let mut n = Names::new(&cx, &mut known);
    assert_eq!(n.ty(a), first);
    assert_ne!(n.ty(b), first);
    n.def(DefId(2));
    assert_eq!((known.one_name, known.one_number), (1, 0));
}

/// Four functions a save, in turn: one that isn't what the record has is found by the save that comes to it.
#[test]
fn a_record_of_another_program_is_found_out() {
    let mut cx = Ctx::new(&[], 0);
    (0..6).for_each(|_| cx.defs.push(None));
    let fns: Vec<DefId> = (0..6).map(DefId).collect();
    let mixed = |cx: &mut Ctx| Record::of(cx, &fns, Known::default()).mixed_up(DefId(5));
    let record = mixed(&mut cx);
    assert!(record.holds_in_a_save(&mut cx, &[]));
    assert!(!record.holds_in_a_save(&mut cx, &[]));
    // Not where the edit is what made it another.
    let record = mixed(&mut cx);
    for _ in 0..3 {
        assert!(record.holds_in_a_save(&mut cx, &[DefId(5)]));
    }
}
