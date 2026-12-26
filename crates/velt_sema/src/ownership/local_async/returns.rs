//! Whether a function may be a value of a function type by what it returns.

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId, TyKind};

/// May function `g`, by what it returns, be a value of a function type that returns `ret`? One that
/// returns nothing (`async () => { … }`) is none that returns an object or a number.
pub(super) fn returns(cx: &Ctx, g: DefId, ret: TyId) -> bool {
    let settled = |t: TyId| match cx.ty.kind(t) {
        TyKind::Promise(v, _) => *v,
        _ => t,
    };
    let ret = settled(ret);
    let value = matches!(
        cx.ty.kind(ret),
        TyKind::Adt(..)
            | TyKind::Dyn(..)
            | TyKind::Array(_)
            | TyKind::Map(..)
            | TyKind::Tuple(_)
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
    );
    if !value || cx.dynamic(ret).is_some() {
        return true;
    }
    let made = match &cx.defs[g.0 as usize] {
        Some(Def::Fn(f)) => Some(f.ret),
        _ => cx.try_fn(g).map(|f| f.ret),
    };
    made.is_none_or(|t| !matches!(cx.ty.kind(settled(t)), TyKind::Unit))
}

/// [`returns`], for a function that is such a value itself, with nothing around it that may give
/// another result: by all the type says.
pub(super) fn returns_as(cx: &Ctx, g: DefId, ret: TyId) -> bool {
    let (made, awaits) = match &cx.defs[g.0 as usize] {
        Some(Def::Fn(f)) => (f.ret, f.is_async),
        _ => return returns(cx, g, ret),
    };
    let settled = |t: TyId| match cx.ty.kind(t) {
        TyKind::Promise(v, _) => (*v, true),
        _ => (t, false),
    };
    let ((made, promise), (want, wanted)) = (settled(made), settled(ret));
    returns(cx, g, ret)
        && (!wanted || promise || awaits || cx.dynamic(made).is_some())
        && (matches!(cx.ty.kind(want), TyKind::Unit) || super::passed::related(cx, made, want, 0))
}
