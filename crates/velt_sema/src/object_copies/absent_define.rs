//! `Object.defineProperty(x, "k", { value })` of a field that `x`'s type declares as optional. Of a
//! property `x` has, it is an assignment, the property's attributes staying as they are. One that `x`
//! lacks is new in JavaScript: read-only, not enumerable and not configurable, attributes that Velt
//! keeps for no field (#4962). A program that would see them (it writes or deletes a field of that
//! name on such an object, or prints, serializes, lists the keys of or spreads one) stops at the
//! definition, with a message, where the property is new. Any other goes on.
//!
//! That is known once every body is checked, so the program is checked again, as for a type whose
//! values are frozen: the key ([`key`]) rides among those of `crate::freezable`.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{holds_by, related, Seen, Write};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// The key, among `ObjectState::frozen_keys`, of a program that would see the attributes of a new
/// property `name` (module docs).
pub(crate) fn key(name: &str) -> String {
    format!("!{name}")
}

/// Finds the definitions in `defines` whose property the program would see (module docs).
pub(super) fn check(
    cx: &mut Ctx,
    defines: &[(TyId, String, Span)],
    seen: &[(TyId, Span, Seen)],
    writes: &[Write],
) {
    for (t, name, at) in defines {
        if would_see(cx, (*t, name, *at), seen, writes) {
            cx.objects.frozen_found.insert(key(name));
        }
    }
}

fn would_see(
    cx: &mut Ctx,
    (t, name, at): (TyId, &str, Span),
    seen: &[(TyId, Span, Seen)],
    writes: &[Write],
) -> bool {
    let holds = |cx: &mut Ctx, x: TyId| {
        let mut is = |cx: &mut Ctx, y: TyId| related(cx, y, t);
        holds_by(cx, x, &mut is, &mut FxHashSet::default())
    };
    let look = |how: Seen| {
        matches!(
            how,
            Seen::Printed | Seen::Serialized | Seen::Keys | Seen::Spread(_)
        )
    };
    if seen.iter().any(|&(x, _, how)| look(how) && holds(cx, x)) {
        return true;
    }
    // Through a value of a dynamic type, where one of these objects is converted to that.
    let dynamic = (seen.iter()).any(|&(x, _, how)| matches!(how, Seen::Dynamic(_)) && holds(cx, x));
    if dynamic && (seen.iter()).any(|&(x, _, how)| look(how) && cx.dynamic(x).is_some()) {
        return true;
    }
    (writes.iter()).any(|w| {
        w.span != at
            && (w.name.is_empty() || w.name == name)
            && match w.ty {
                _ if w.dynamic => dynamic,
                Some(x) => related(cx, x, t),
                None => true,
            }
    })
}
