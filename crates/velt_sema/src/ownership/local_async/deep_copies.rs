//! Values that nothing captured is a part of, for [`super::reach`]: a deep copy (`d.clone()`,
//! `structuredClone(d)`), what a function that returns nothing else gives (`const copy = (d: Data) =>
//! d.clone()`), and an array of such (`rows.map((r) => r.clone())`). Other copies are of the value
//! itself, and share what it holds (`rows.slice()[0]` is `rows[0]`).

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::type_reach::Look;

use super::changes::{in_library, unconverted};
use super::fn_names::callee_name;
use super::reach::Values;

/// How many functions down a returned copy is looked for.
const MAX_CALLS: u8 = 4;

/// How many levels of a type are searched for a class that copies itself.
const MAX_LEVELS: u32 = 12;

/// Is `e` such a value? `false` where it isn't known.
pub(super) fn deep_copy(cx: &mut Ctx, e: &Expr) -> bool {
    copied(cx, e, MAX_CALLS)
}

fn copied(cx: &mut Ctx, e: &Expr, calls: u8) -> bool {
    let e = match &e.kind {
        E::Await(x) => unconverted(x),
        _ => unconverted(e),
    };
    let E::Call { callee, args } = &e.kind else {
        return false;
    };
    match callee {
        Callee::Intrinsic(Intrinsic::Clone) => !copies_itself(cx, e.ty),
        Callee::Def(d, _) if in_library(cx, *d) => {
            let name = callee_name(cx, *d).map(|(n, _)| n).unwrap_or_default();
            match (name.as_str(), args.get(1).map(|a| &unconverted(a).kind)) {
                ("structuredClone", _) => true,
                ("map", Some(E::Closure(k))) => returns_copies(cx, *k, calls),
                _ => false,
            }
        }
        Callee::Def(d, _) => returns_copies(cx, *d, calls),
        _ => false,
    }
}

/// Is each value `d` returns one?
fn returns_copies(cx: &mut Ctx, d: DefId, calls: u8) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    if calls == 0 {
        return false;
    }
    let values = Values::of(f).0;
    !values.is_empty() && values.iter().all(|x| copied(cx, x, calls - 1))
}

/// May a copy of a `t` run a `clone()` of the program's, which may give away what it likes
/// ([`Ctx::own_clone`])?
fn copies_itself(cx: &mut Ctx, t: TyId) -> bool {
    let mut look = |cx: &mut Ctx, t: TyId| match cx.ty.kind(t).clone() {
        TyKind::Param(_) => Look::Found,
        TyKind::Shared(_) | TyKind::Dyn(..) | TyKind::FnPtr { .. } => Look::Stop,
        TyKind::Adt(d, _) if cx.own_clone(d).is_some_and(|m| !in_library(cx, m)) => Look::Found,
        k => Look::Parts(cx.parts_of(k)),
    };
    cx.find_within(t, MAX_LEVELS, &mut look).is_some()
}
