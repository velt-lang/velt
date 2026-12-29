//! Which of the program's function values a call of one may run, by the type it is called through.

use super::stores::Stores;
use crate::ctx::Ctx;
use crate::hir::{DefId, Expr, TyId, TyKind};

/// The function values of the program that a call of the function value `f` may run; `None`
/// where they are not all known.
pub(super) fn run_by_call(cx: &Ctx, stores: &Stores, f: &Expr) -> Option<Vec<DefId>> {
    let called = called_through(cx, f)?;
    stores.looked_around.set(true);
    Some(fitting(cx, stores, called))
}

/// The function type a call of the function value `f` goes through; `None` where what it may run is not
/// all known.
pub(super) fn called_through(cx: &Ctx, f: &Expr) -> Option<TyId> {
    let mut t = f.ty;
    while let TyKind::Option(x, _) = cx.ty.kind(t) {
        t = *x;
    }
    // std checked before the program is known: the value may be any of its.
    let known = matches!(cx.ty.kind(t), TyKind::FnPtr { .. }) && !cx.makes_unit();
    known.then_some(t)
}

/// The function values of the program that a call through the function type `t` may run.
pub(super) fn fitting(cx: &Ctx, stores: &Stores, t: TyId) -> Vec<DefId> {
    let TyKind::FnPtr { params, ret, .. } = cx.ty.kind(t) else {
        return vec![];
    };
    let values = stores.values.iter().copied();
    values.filter(|v| fits(cx, *v, params, *ret)).collect()
}

/// May function value `v` of the program be the one a call through type `params => ret` runs?
/// A value is only called through its own type: one given for another is wrapped in a closure of
/// that type (`body::expr::coerce`). A closure may be written with fewer params, and with a
/// result where none is wanted.
fn fits(cx: &Ctx, v: DefId, params: &[TyId], ret: TyId) -> bool {
    let info = cx.fn_info(v);
    let own = info.params.iter().map(|p| p.ty);
    let same = |(a, b): (TyId, &TyId)| same_type(cx, a, *b);
    (info.rest || info.params.len() <= params.len() && own.zip(params).all(same))
        && (matches!(cx.ty.kind(ret), TyKind::Unit) || same_type(cx, info.ret, ret))
}

/// May `a` and `b` be one type, a type parameter standing for any?
fn same_type(cx: &Ctx, a: TyId, b: TyId) -> bool {
    use TyKind::{Adt, Array, Bool, Float, Int, Never, Option, Str, Tuple, Unit};
    let all = |xs: &[TyId], ys: &[TyId]| {
        xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| same_type(cx, *x, *y))
    };
    a == b
        || match (cx.ty.kind(a), cx.ty.kind(b)) {
            (Never, _) => true,
            (Adt(d, xs), Adt(e, ys)) => d == e && all(xs, ys),
            (Array(x), Array(y)) | (Option(x, _), Option(y, _)) => same_type(cx, *x, *y),
            (Tuple(xs), Tuple(ys)) => all(xs, ys),
            (x, y) => {
                let own = |t: &TyKind| {
                    matches!(
                        t,
                        Int(_)
                            | Float(_)
                            | Bool
                            | Str
                            | Unit
                            | Array(_)
                            | Tuple(_)
                            | Option(..)
                            | Adt(..)
                    )
                };
                // Anything else (a type parameter, `any`, an interface) may be the other one.
                !(own(x) && own(y))
            }
        }
}
