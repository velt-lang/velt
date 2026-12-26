//! Values whose copies are interchangeable with the original (std's handles), for the stores
//! a `read` callback makes (`stores`).

use super::summary::Summaries;
use crate::ctx::Ctx;
use crate::hir::TyKind;

/// A struct whose fields are plain values, strings, `shared` values or such structs (std's
/// handles: a `TcpStream`, a `WebSocket` with its `shared` queue), none of them ever assigned:
/// nothing in it belongs to one copy only, and no copy can change, so a copy and the original
/// are interchangeable.
pub(super) fn is_handle(cx: &mut Ctx, s: &Summaries, t: crate::hir::TyId, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    let t = cx.brand_base(t).unwrap_or(t);
    if cx.is_copy(t) || cx.is_string_value(t) {
        return true;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Shared(_) => true,
        TyKind::Option(e, _) => is_handle(cx, s, e, depth + 1),
        TyKind::Adt(d, args)
            if Some(d) != cx.mutex_ty() && cx.class_of(t).is_none() && !s.assigned.contains(&d) =>
        {
            let Some(fields) = cx.adt(d).map(|a| {
                a.fields
                    .iter()
                    .map(|f| f.ty)
                    .collect::<Vec<crate::hir::TyId>>()
            }) else {
                return false;
            };
            fields.into_iter().all(|f| {
                let f = cx.subst(f, &args);
                is_handle(cx, s, f, depth + 1)
            })
        }
        _ => false,
    }
}
