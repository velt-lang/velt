//! What a type may mention ([`crate::hir::Mentions`]) against a walk of the whole type.

use super::Types;
use crate::hir::{DefId, Mentions, Nothing, TyId, TyKind, TyOp};

/// Types of every kind with parts, over a parameter, an error, a C pointer and none of them, two
/// levels deep, and the twins.
fn types() -> Types {
    let mut ty = Types::new();
    let param = ty.intern(TyKind::Param(0));
    let ptr = ty.intern(TyKind::Ptr(ty.i32));
    let mut parts = vec![ty.f64, param, ty.error, ptr];
    for _ in 0..2 {
        let mut made = vec![];
        for &p in &parts {
            let n = ty.f64;
            for k in [
                TyKind::Adt(DefId(0), vec![n, p]),
                TyKind::Dyn(DefId(1), vec![p]),
                TyKind::Tuple(vec![n, p]),
                TyKind::Op(TyOp::Intersect, vec![n, p]),
                TyKind::Array(p),
                TyKind::Option(p, Nothing::Null),
                TyKind::Option(p, Nothing::Both),
                TyKind::Shared(p),
                TyKind::Ptr(p),
                TyKind::Map(n, p),
                TyKind::Result(p, n),
                TyKind::Promise(n, p),
            ] {
                made.push(ty.intern(k));
            }
            for (params, ret, throws) in [(vec![p], n, n), (vec![], p, n), (vec![], n, p)] {
                made.push(ty.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest: false,
                }));
            }
            made.push(ty.readonly_array(p));
            let maybe = ty.intern(TyKind::Option(p, Nothing::Undefined));
            made.push(ty.void_union(maybe));
            let any = ty.str_;
            made.push(ty.any_or(any, p));
            made.push(ty.overload_any(any, p));
        }
        parts = made;
    }
    ty
}

#[test]
fn a_type_that_may_not_mention_a_kind_has_none_in_it() {
    let mut ty = types();
    let all = (0..ty.table.len() as u32).map(TyId);
    let mut without = [0; 4];
    for t in all {
        let has = |f: &dyn Fn(&TyKind) -> bool| ty.any_in(t, &mut |_, k| f(k));
        for (i, (what, found)) in [
            (Mentions::PARAM, has(&|k| matches!(k, TyKind::Param(_)))),
            (Mentions::OP, has(&|k| matches!(k, TyKind::Op(..)))),
            (Mentions::PTR, has(&|k| matches!(k, TyKind::Ptr(_)))),
            (Mentions::ERROR, has(&|k| matches!(k, TyKind::Error))),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(!found || ty.table.may_mention(t, what), "{:?}", ty.kind(t));
            without[i] += usize::from(!ty.table.may_mention(t, what));
        }
        // What a substitution may change is found too, where the type's kind doesn't show it.
        let arg = ty.str_;
        let f = &mut |k: &TyKind| matches!(k, TyKind::Param(_)).then_some(arg);
        let walked = ty.map(t, f);
        assert_eq!(ty.subst(t, &[arg]), walked, "{:?}", ty.kind(t));
        assert_eq!(ty.subst_known(t, &[Some(arg)]), walked);
    }
    // And most types have none of a kind.
    assert!(without.iter().all(|&n| n > 100), "{without:?}");
}
