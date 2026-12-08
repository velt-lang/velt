//! What tells lowering's tuple views (velt_vir `tuple_view.rs`) that the program may have one:
//! [`Construct::TupleView`], which demands std's tuple view hooks and their class. Lowering makes
//! a view where the program's own code converts an `any` to a tuple type: an `AnyTo` to a type
//! holding one, or the glue of a value put into an `any` (a function taking a tuple, a class
//! with a tuple field) converting what a call or a write through the `any` passes. A program
//! without either has no view and no `TupleView` class, so its classes keep their ids.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::Construct;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// What one definition of a non-std module tells the tuple views: its `AnyTo` targets (`to`)
/// and the `(value, any)` types of its `ToDyn`s (`into`).
pub(super) fn note_tuple_conversions(cx: &mut Ctx, to: &[TyId], into: &[(TyId, TyId)]) {
    if cx.lazy.live.present & Construct::TupleView.bit() != 0 {
        return;
    }
    let held = (into.iter()).filter(|(_, d)| cx.dynamic(*d).is_some());
    let types: Vec<TyId> = to.iter().copied().chain(held.map(|(v, _)| *v)).collect();
    let mut seen = FxHashSet::default();
    if types.into_iter().any(|t| may_hold_tuple(cx, t, &mut seen)) {
        cx.lazy.live.present |= Construct::TupleView.bit();
    }
}

/// May a value of type `t` hold a tuple, or take or give one through `any` (a function's
/// parameter or result, a field or a method of a class of the program's)? A type parameter or an
/// interface of the program's may be anything.
fn may_hold_tuple(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    let kind = cx.ty.kind(t).clone();
    let mut parts = crate::types::contents(&kind);
    match kind {
        TyKind::Tuple(_) | TyKind::Param(_) => return true,
        TyKind::Dyn(d, _) if cx.dynamic(t).is_none() => {
            if cx.iface(d).is_some_and(|i| !cx.modules[i.module].is_std) {
                return true;
            }
        }
        TyKind::Closure(f) => {
            let info = cx.fn_info(f);
            parts.extend(info.params.iter().map(|p| p.ty));
            parts.push(info.ret);
        }
        TyKind::Adt(d, _) => {
            if let Some(a) = cx.adt(d).filter(|a| !cx.modules[a.module].is_std) {
                parts.extend(a.fields.iter().map(|f| f.ty));
                for m in a.methods.values() {
                    let info = cx.fn_info(m.def);
                    parts.extend(info.params.iter().map(|p| p.ty));
                    parts.push(info.ret);
                }
            }
            if let Some(e) = cx.enum_info(d) {
                parts.extend(e.variants.iter().flat_map(|v| v.payload.iter().copied()));
            }
        }
        _ => {}
    }
    parts.into_iter().any(|p| may_hold_tuple(cx, p, seen))
}
