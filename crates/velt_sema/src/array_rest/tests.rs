//! What `readonly` before a tuple type means to the type.

use velt_common::Span;
use velt_syntax::ast::{Ident, TypeExpr, TypeExprKind};

use crate::ctx::{Ctx, ModuleScope};
use crate::resolve::TyEnv;

fn ty(kind: TypeExprKind) -> TypeExpr {
    let span = Span::DUMMY;
    TypeExpr { kind, span }
}

fn named(name: &str) -> TypeExpr {
    let name = Ident {
        name: name.into(),
        span: Span::DUMMY,
    };
    ty(TypeExprKind::Named {
        path: vec![name],
        args: vec![],
    })
}

fn rest_of(elem: &str) -> TypeExpr {
    let array = ty(TypeExprKind::Array(Box::new(named(elem))));
    ty(TypeExprKind::TupleRest(Box::new(array)))
}

/// `readonly [A, B]` is the type `[A, B]` is, as before the flag (#5004); so is one whose spread
/// is of a tuple.
#[test]
fn a_tuple_of_fixed_length_is_one_type_with_and_without_readonly() {
    let mut cx = Ctx::new(&[], 0);
    cx.scopes.push(ModuleScope::default());
    let env = TyEnv::default();
    let pair = [named("string"), named("number")];
    let spread = TypeExprKind::Tuple {
        elems: pair.to_vec(),
        readonly: true,
    };
    let spread = ty(TypeExprKind::TupleRest(Box::new(ty(spread))));
    for elems in [pair.to_vec(), vec![], vec![named("boolean"), spread]] {
        let mutable = cx.resolve_tuple(&elems, false, &env);
        let readonly = cx.resolve_tuple(&elems, true, &env);
        assert_eq!(mutable, readonly);
        assert!(!cx.ty.is_readonly_array(readonly));
        assert!(cx.ty.array_rest_of(readonly).is_none());
    }
    assert!(cx.diags.is_empty());
}

/// Only `readonly [X, ...T[]]` is a type; without `readonly` it is an error.
#[test]
fn an_array_rest_is_a_type_with_readonly_alone() {
    let mut cx = Ctx::new(&[], 0);
    cx.scopes.push(ModuleScope::default());
    let env = TyEnv::default();
    let elems = [named("string"), rest_of("number")];
    let t = cx.resolve_tuple(&elems, true, &env);
    let parts = (vec![cx.ty.str_], cx.ty.f64);
    assert_eq!(cx.ty.array_rest_of(t), Some(&parts));
    assert!(cx.ty.is_readonly_array(t) && cx.diags.is_empty());
    assert_eq!(cx.resolve_tuple(&elems, false, &env), cx.ty.error);
    assert_eq!(cx.diags.len(), 1);
}
