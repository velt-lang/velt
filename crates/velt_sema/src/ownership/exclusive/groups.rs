//! Which declared params of a function may be the same value (`f(a, a)`), for the checks of
//! this module.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{FnDef, LocalId, TyId, TyKind};

/// The non-Copy declared params of `f` (`this` too, `with_self`), each with the first param it may
/// be the same value as (itself if none). With `parts`, only params whose value may have parts
/// a call can replace: a string or a function value is never the object a part was read from.
pub(super) fn alias_groups(
    cx: &mut Ctx,
    f: &FnDef,
    with_self: bool,
    parts: bool,
) -> FxHashMap<LocalId, LocalId> {
    let mut out = FxHashMap::default();
    let first = f.captures.len() + usize::from(f.self_ty.is_some() && !with_self);
    // Params that may be the same value (directly or through another, `any`) are one place.
    let params: Vec<(LocalId, TyId)> = f.params[first..]
        .iter()
        .filter(|p| {
            let partless = matches!(
                cx.ty.kind(p.ty),
                TyKind::Str | TyKind::FnPtr { .. } | TyKind::Closure(_)
            );
            !cx.is_copy(p.ty) && !(parts && partless)
        })
        .map(|p| (p.local, p.ty))
        .collect();
    let mut set: Vec<usize> = (0..params.len()).collect();
    fn find(set: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while set[r] != r {
            r = set[r];
        }
        set[i] = r;
        r
    }
    for i in 0..params.len() {
        for j in 0..i {
            let (a, b) = (params[i].1, params[j].1);
            let same = match parts {
                true => may_hold_one(cx, a, b),
                false => may_be_same_value(cx, a, b),
            };
            if same {
                let (ri, rj) = (find(&mut set, i), find(&mut set, j));
                set[ri.max(rj)] = ri.min(rj);
            }
        }
    }
    for i in 0..params.len() {
        let root = params[find(&mut set, i)].0;
        out.insert(params[i].0, root);
    }
    out
}

/// Can one value be of type `a` and of type `b` at once (so params of those types may be the
/// same object)? Not instances of two classes neither of which extends the other, nor an array
/// and a class instance, nor a function and a value of a type no function has, nor a function and an
/// `any`: that may hold the very function, but what changes it (`to.out = v`) gives the function
/// properties and leaves the value it is called by as it was. Anything else (object types, which are
/// structural and which an `any` makes of an array too, interfaces, `any`, type parameters, unions)
/// may be.
fn may_be_same_value(cx: &mut Ctx, a: TyId, b: TyId) -> bool {
    if a == b {
        return true;
    }
    if is_function(cx, a) && never_function(cx, b) || is_function(cx, b) && never_function(cx, a) {
        return false;
    }
    if is_function(cx, a) && cx.dynamic(b).is_some()
        || is_function(cx, b) && cx.dynamic(a).is_some()
    {
        return false;
    }
    let class = |t: TyId| cx.class_of(t).map(|(d, _)| d);
    match (class(a), class(b)) {
        (Some(x), Some(y)) => cx.class_extends(x, y) || cx.class_extends(y, x),
        (Some(_), None) => !matches!(cx.ty.kind(b), TyKind::Array(_)),
        (None, Some(_)) => !matches!(cx.ty.kind(a), TyKind::Array(_)),
        (None, None) => true,
    }
}

/// Is `t` a function type (`| null` looked through)?
fn is_function(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Option(inner, _) => is_function(cx, *inner),
        TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
        _ => false,
    }
}

/// Is no value of type `t` a function? An object type, an interface or a class without a call
/// signature: a function converts to none, also not one with properties. (An `any` that holds
/// one gives an object type its properties, which no call of the function goes through.) An
/// array, a text. Not `any`, `unknown`, `object` and `Function`, a type parameter, or a union
/// one of whose members may be a function.
fn never_function(cx: &mut Ctx, t: TyId) -> bool {
    if let Some(members) = cx.union_members(t) {
        return members.into_iter().all(|m| m != t && never_function(cx, m));
    }
    match *cx.ty.kind(t) {
        TyKind::Option(inner, _) => never_function(cx, inner),
        TyKind::Adt(..) => !cx.is_callable_object(t) && cx.c_fn_pointee(t).is_none(),
        TyKind::Dyn(..) => cx.dynamic(t).is_none() && cx.generic_sig(t).is_none(),
        TyKind::Array(_) | TyKind::Str => true,
        _ => false,
    }
}

/// Can params of types `a` and `b` hold one object whose parts a call may replace? The same type,
/// two classes one of which extends the other, or a class beside an interface, a type parameter,
/// `any` or `unknown` (`| null` looked through), or a union one of whose members may be. A
/// narrower [`may_be_same_value`]: a `shared<T>` beside a class, or two different object types,
/// are told apart.
fn may_hold_one(cx: &mut Ctx, a: TyId, b: TyId) -> bool {
    let strip = |cx: &Ctx, t: TyId| match cx.ty.kind(t) {
        TyKind::Option(inner, _) => *inner,
        _ => t,
    };
    let (a, b) = (strip(cx, a), strip(cx, b));
    if a == b {
        return true;
    }
    // `A2 | B2` beside `A2`: member by member (a union's members are not unions).
    for (u, other) in [(a, b), (b, a)] {
        if let Some(members) = cx.union_members(u) {
            return members
                .into_iter()
                .any(|m| m != u && may_hold_one(cx, m, other));
        }
    }
    let open =
        |t| cx.dynamic(t).is_some() || matches!(cx.ty.kind(t), TyKind::Param(_) | TyKind::Dyn(..));
    if open(a) || open(b) {
        return true;
    }
    let class = |t: TyId| cx.class_of(t).map(|(d, _)| d);
    match (class(a), class(b)) {
        (Some(x), Some(y)) => cx.class_extends(x, y) || cx.class_extends(y, x),
        _ => false,
    }
}
