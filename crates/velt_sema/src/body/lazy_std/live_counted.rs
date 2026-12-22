//! What the fields of a live class demand (`live.rs` `live_types_of`): the weak core for a `weak`
//! one, the cycle collector where they may hold a counted value.

use velt_common::std_hooks::Construct;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// Notes the constructs that the fields of the live type `d` demand.
pub(super) fn note_class(cx: &mut Ctx, d: DefId) {
    let Some(a) = cx.adt(d) else {
        return;
    };
    // A class whose fields may hold counted values may hold a reference cycle: lowering
    // releases the cycle-capable ones through std's collector (velt_vir `rc.rs`
    // `release_tracked`). Not one std marks `@acyclic()` (a copy-on-write tree).
    let cycles = cx.lazy.live.present & Construct::Cycles.bit() == 0
        && a.kind == crate::hir::AdtKind::Class
        && a.fields.iter().any(|f| may_hold_counted(cx, f.ty))
        && !crate::decorators::acyclic::marked(cx, d);
    // A `weak` field's reads, writes and drop call the weak core's hooks (`weak_fields`).
    if a.fields.iter().any(|f| f.weak) {
        cx.lazy.live.present |= Construct::Weak.bit();
    }
    if cycles {
        cx.lazy.live.present |= Construct::Cycles.bit();
    }
}

/// Can a value of type `t` hold a class object, a closure, an interface or dynamic value, or
/// anything else whose type lowering may find cycle-capable (`Construct::Cycles`, `live.rs`
/// `live_types_of`)? Not numbers, booleans, strings, symbols or literals, nor arrays, options,
/// tuples, maps and structs of them only, nor a shared value or a pointer (never in a cycle the
/// collector sees). Anything else, and a struct nested deeper than the walk looks, may.
fn may_hold_counted(cx: &Ctx, t: TyId) -> bool {
    holds_counted(cx, t, 0)
}

fn holds_counted(cx: &Ctx, t: TyId, depth: u32) -> bool {
    if depth > 8 {
        return true;
    }
    match cx.ty.kind(t) {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Symbol
        | TyKind::Simd(_)
        | TyKind::Literal(_)
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Shared(_)
        | TyKind::Ptr(_) => false,
        TyKind::Array(e) | TyKind::Option(e, _) => holds_counted(cx, *e, depth + 1),
        TyKind::Map(k, v) => holds_counted(cx, *k, depth + 1) || holds_counted(cx, *v, depth + 1),
        TyKind::Tuple(ts) => ts.iter().any(|&e| holds_counted(cx, e, depth + 1)),
        TyKind::Adt(d, args) if args.is_empty() => match cx.adt(*d) {
            Some(a) if a.kind == crate::hir::AdtKind::Struct => {
                a.fields.iter().any(|f| holds_counted(cx, f.ty, depth + 1))
            }
            _ => true,
        },
        _ => true,
    }
}
