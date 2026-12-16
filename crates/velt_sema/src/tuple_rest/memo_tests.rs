//! `Ctx::memo_canon`: no canonical form is remembered while open tuple shapes are kept.

use crate::ctx::{Ctx, ModuleScope};
use crate::hir::{Nothing, TyKind};

/// A `T | void` canonicalized while open tuple shapes are kept (`type_level.open_rest`, an array
/// literal or an arrow checked against `[X, ...?]`) leaves no memo entry, as every other kind
/// of type does: its form then may differ from the usual one. Outside such a check it is
/// remembered.
#[test]
fn a_void_union_is_not_remembered_while_open_tuple_shapes_are_kept() {
    let mut cx = Ctx::new(&[], 0);
    cx.scopes.push(ModuleScope::default());
    let f64_ = cx.ty.f64;
    let plain = cx.ty.intern(TyKind::Option(f64_, Nothing::Undefined));
    let t = cx.ty.void_union(plain);
    assert!(cx.ty.is_void_union(t));
    cx.type_level.open_rest = true;
    cx.canon(t);
    assert!(
        !cx.canon_memo.contains_key(&t),
        "remembered while open shapes are kept"
    );
    cx.type_level.open_rest = false;
    cx.canon(t);
    assert!(cx.canon_memo.contains_key(&t), "remembered after");
}
