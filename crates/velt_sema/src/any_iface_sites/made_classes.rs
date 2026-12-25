//! The instantiations of generic classes the program makes objects of, as the sites instantiating
//! the definitions they are made in give them.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{callers_of, carry, collect};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The instantiations of the generic classes `classes` the program makes (`new G<T[]>(…)` in a
/// generic function too: once per type it is called with), with no type parameters left.
pub(crate) fn made_instances(cx: &mut Ctx, classes: &FxHashSet<DefId>) -> Vec<TyId> {
    if classes.is_empty() {
        return vec![];
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    let mut start: Vec<(DefId, TyId, usize, Span)> = vec![];
    for (d, u) in &units {
        for (g, targs, span) in u.sites.iter().filter(|s| classes.contains(&s.0)) {
            start.push((*d, cx.ty.intern(TyKind::Adt(*g, targs.clone())), 0, *span));
        }
    }
    let mut out = vec![];
    carry(cx, &callers, start, &mut |_, t, _, _| out.push(t));
    out.sort_unstable_by_key(|t| t.0);
    out.dedup();
    out
}
