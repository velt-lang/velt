//! The values `Object.defineProperty` of a dynamic value is given, as the sites instantiating
//! their definitions make them (`added_define_fns`).

use velt_common::Span;

use super::{callers_of, carry, collect};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// The types of the values `Object.defineProperty` of a dynamic value is given, before their
/// conversion to `any` (`result` of `Object.defineProperty(result as object, …)`), as each site
/// instantiating their definitions makes them (substituted, through the generic definitions in
/// between), with the call's span; and the types of the descriptors' values (`added_define_fns`).
pub(crate) fn added_define_values(cx: &mut Ctx) -> (Vec<(TyId, Span)>, Vec<TyId>) {
    // Reported later, as in `instantiated_conversions`.
    if crate::instantiation_cycles::has_growing_cycle(cx) {
        return (vec![], vec![]);
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    let mut spans = vec![];
    let mut start = vec![];
    let mut values = vec![];
    for (d, u) in &units {
        for &(t, value, span) in &u.defines {
            start.push((*d, t, spans.len(), span));
            spans.push(span);
            values.extend(value.map(|v| (*d, v, 0, span)));
        }
    }
    let mut out = vec![];
    carry(cx, &callers, start, &mut |_, t, k, _| {
        out.push((t, spans[k]))
    });
    out.sort_unstable_by_key(|(t, s)| (s.file.0, s.lo, t.0));
    out.dedup();
    let mut given = vec![];
    carry(cx, &callers, values, &mut |_, t, _, _| given.push(t));
    given.sort_unstable_by_key(|t| t.0);
    given.dedup();
    (out, given)
}
