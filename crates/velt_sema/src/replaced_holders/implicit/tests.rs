//! What a type reaches, asked in any order and gathered once.

use super::*;
use crate::defs::{EnumInfo, VariantInfo};
use velt_common::{FileId, Span};

/// Three types with one part each: `A` holds a `B`, which has a hook and holds an `A`, and `X`
/// holds a `B`.
fn program() -> (Ctx<'static>, [TyId; 3]) {
    let mut cx = Ctx::new(&[], 0);
    let [a, b, x] = [0, 1, 2].map(|i| cx.ty.intern(TyKind::Adt(DefId(i), vec![])));
    for (name, part) in [("A", b), ("B", a), ("X", b)] {
        cx.info.push(DefInfo::Enum(Box::new(EnumInfo {
            name: name.into(),
            qual_name: name.into(),
            span: Span::new(FileId(0), 0, 0),
            generics: Default::default(),
            variants: vec![VariantInfo {
                name: "part".into(),
                payload: vec![part],
                discriminant: 0,
                str_value: None,
            }],
            is_union: false,
            decl: None,
        })));
    }
    (cx, [a, b, x])
}

fn implicit() -> Implicit {
    Implicit {
        hooks: FxHashMap::from_iter([(DefId(1), (vec![DefId(9)], vec![]))]),
        family: Default::default(),
        impls: Default::default(),
        generators: vec![],
        captures: vec![],
        captures_reach: false,
        weak_map: None,
        weak_entries: vec![],
        memo: Default::default(),
        cut: std::cell::Cell::new(usize::MAX),
        visited: Default::default(),
        numbers: RefCell::default(),
        parts: Default::default(),
        reached: Default::default(),
        every: Default::default(),
        dynamic: None,
    }
}

/// A program's bodies ask about the same few types over and over: each is answered once, and all
/// that hold a type parameter share one list.
#[test]
fn the_hooks_of_a_type_are_gathered_once() {
    let (mut cx, [a, b, _]) = program();
    let [t, u] = [0, 1].map(|i| cx.ty.intern(TyKind::Param(i)));
    let list = cx.ty.intern(TyKind::Array(t));
    let im = implicit();
    let of = |t| im.hooks_reached(&cx, t, Runs::AtEnd);
    assert!(Rc::ptr_eq(&of(a), &of(a)));
    assert!(Rc::ptr_eq(&of(t), &of(u)) && Rc::ptr_eq(&of(t), &of(list)));
    assert_eq!((&of(b)[..], &of(t)[..]), (&[DefId(9)][..], &[DefId(9)][..]));
    assert!(of(TyId(0)).is_empty());
}

/// What a type reaches is the same whatever was asked before: a walk that leaves out what it
/// has seen (`X` after `A` in `[A, X]`, whose `B` the walk of `A` has entered) keeps nothing
/// for a later question, at the top of the walk too.
#[test]
fn what_a_type_reaches_does_not_depend_on_the_types_asked_before() {
    let (mut cx, [a, b, x]) = program();
    let s = cx.ty.intern(TyKind::Str);
    let mut tys = vec![a, b, x];
    for t in [[a, x], [x, a], [b, x], [x, s], [a, s], [b, s]] {
        let t = cx.ty.intern(TyKind::Tuple(t.to_vec()));
        let nested = cx.ty.intern(TyKind::Tuple(vec![a, t]));
        tys.extend([t, nested, cx.ty.intern(TyKind::Map(t, x))]);
    }
    for &first in &tys {
        for &then in &tys {
            let im = implicit();
            im.reach(&cx, first);
            assert_eq!(
                im.hooks_reached(&cx, then, Runs::AtEnd)[..],
                [DefId(9)],
                "{:?} after {:?}",
                cx.ty.kind(then),
                cx.ty.kind(first)
            );
        }
    }
}
