//! Whether one look the program makes at a type shows that a copy was made ([`sees`]).

use rustc_hash::FxHashSet;

use velt_common::Span;

use super::{compared, derived, dynamic_holds, related, Copy, Dynamic, Seen};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// Does looking at a `t` (`how`) show that `c` made a copy?
pub(super) fn sees(
    cx: &mut Ctx,
    (c, ci): (&Copy, usize),
    (t, span, how): (TyId, Span, Seen),
    in_keys: &[String],
    looks: &Dynamic,
) -> bool {
    // A look at a dynamic value itself counts only when that value may be the copy (a generic
    // copy's flow is not followed: any may be it).
    let dynamic_holds = |cx: &mut Ctx, c: &Copy, ci: usize, looks: &Dynamic| {
        dynamic_holds(cx, c, ci, looks) && (c.generic || looks.may_see(cx, ci, span))
    };
    if super::assign::source_seen(cx, c, t, how, in_keys, looks) {
        return true;
    }
    match how {
        // The copy lacks a key the source has. A test at an instance of generic code, or of
        // `Reflect.has`, is of the whole type (`T` at `A | null`), and may be for a key the
        // converted-to type has.
        // A test of a dynamic value (an `any`, a proxy) may be of any object the program made
        // dynamic, the copy among them.
        Seen::In(i) | Seen::Read(i) => {
            let k = &in_keys[i as usize];
            let t = cx.ty.opt_payload(t).unwrap_or(t);
            let members = cx.union_members(t).unwrap_or_else(|| vec![t]);
            let dynamic = members.iter().any(|&m| cx.dynamic(m).is_some());
            (members.into_iter().any(|m| related(cx, m, c.to))
                || (dynamic && dynamic_holds(cx, c, ci, looks)))
                && cx.declared_presence(c.to, k) == Some(crate::symbols::Presence::No)
                && cx
                    .declared_presence(c.from, k)
                    .is_some_and(|p| p != crate::symbols::Presence::No)
        }
        Seen::Identity | Seen::Key => {
            if c.fresh {
                return false;
            }
            let members = compared(cx, t, &mut FxHashSet::default());
            if members.iter().any(|&m| cx.dynamic(m).is_some()) && dynamic_holds(cx, c, ci, looks) {
                return true;
            }
            members.into_iter().any(|m| related(cx, m, c.to))
        }
        Seen::Dynamic(_) | Seen::FromDynamic => false,
        // A copy of an object type's value (which has exactly its type's fields) with every
        // field in order shows what the original would, as one of a fresh source does.
        // Unless the source may itself be a spread result of a copy (`derived`), which lacks
        // fields Node's object has.
        Seen::Spread(_)
        | Seen::Printed
        | Seen::Serialized
        | Seen::Keys
        | Seen::InAny
        | Seen::ReadAny
            if derived::exempt(cx, c, &looks.derived) =>
        {
            false
        }
        // Into an object literal of a known type: shown only when that object is looked at
        // ([`derived_targets`], checked after the copies).
        Seen::Spread(Some(_)) if cx.dynamic(t).is_none() => false,
        Seen::Spread(_) => {
            derived::spreads(cx, t, c.to)
                || (cx.dynamic(t).is_some() && dynamic_holds(cx, c, ci, looks))
        }
        _ => {
            looks.holds(cx, t, c.to)
                || (looks.holds_dynamic(cx, t) && dynamic_holds(cx, c, ci, looks))
        }
    }
}
