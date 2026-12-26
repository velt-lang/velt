//! The program's conversions of typed values through `any` by a cast (`a as A & B`), as the
//! sites instantiating their definitions make them, and the values it holds as `any` otherwise.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{callers_of, carry, collect, std_def};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The program's conversions of typed values through `any` written with type parameters at the
/// places `sites` (the spans of the values cast: `a as A & B` of an `a: A`, `v as Holder` of a
/// `v: T`), as each site instantiating their definitions makes them: the value's type and the
/// target, with no type parameters left. Each pair is carried as one, so only the values a cast
/// is given meet its target (#4984).
pub(crate) fn instantiated_casts(cx: &mut Ctx, sites: &FxHashSet<Span>) -> Vec<(TyId, TyId)> {
    // Reported later, as in `instantiated_conversions`.
    if sites.is_empty() || crate::instantiation_cycles::has_growing_cycle(cx) {
        return vec![];
    }
    let units = collect(cx);
    let mut start = vec![];
    for (d, u) in &units {
        if std_def(cx, *d) {
            continue;
        }
        for &(from, to, at) in &u.casts {
            let generic = cx.has_type_params(from) || cx.has_type_params(to);
            if generic && sites.contains(&at) {
                let pair = cx.ty.intern(TyKind::Tuple(vec![from, to]));
                start.push((*d, pair, 0, Span::DUMMY));
            }
        }
    }
    if start.is_empty() {
        return vec![];
    }
    let callers = callers_of(&units);
    let mut out = vec![];
    carry(cx, &callers, start, &mut |cx, t, _, _| {
        if let TyKind::Tuple(p) = cx.ty.kind(t) {
            if let [from, to] = p[..] {
                out.push((from, to));
            }
        }
    });
    out.sort_unstable_by_key(|(a, b)| (a.0, b.0));
    out.dedup();
    out
}

/// The types `sites`, each written with type parameters in the definition it comes with, as the
/// sites instantiating that make them, with the number of each.
pub(crate) fn instantiated_types(cx: &mut Ctx, sites: Vec<(DefId, TyId)>) -> Vec<(usize, TyId)> {
    // Reported later, as in `instantiated_conversions`.
    if sites.is_empty() || crate::instantiation_cycles::has_growing_cycle(cx) {
        return vec![];
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    let start = (sites.into_iter().enumerate())
        .map(|(i, (d, t))| (d, t, i, Span::DUMMY))
        .collect();
    let mut out = vec![];
    carry(cx, &callers, start, &mut |_, t, i, _| out.push((i, t)));
    out.sort_unstable_by_key(|(i, t)| (*i, t.0));
    out.dedup();
    out
}

/// The types of the values the program converts to `any` other than by a cast through it (`a as
/// A & B`): [`held_types`](super::held_types) without the casts' own values.
pub(crate) fn held_outside_casts(cx: &mut Ctx) -> Vec<TyId> {
    let units = collect(cx);
    let callers = callers_of(&units);
    // Each cast's value is one of its unit's `held`: the others are held as `any` elsewhere.
    let mut start = vec![];
    for (d, u) in &units {
        let std = std_def(cx, *d);
        let mut held = u.held.clone();
        for (from, ..) in &u.casts {
            if let Some(i) = held.iter().position(|t| t == from) {
                held.swap_remove(i);
            }
        }
        for t in held {
            if !std || cx.has_type_params(t) {
                start.push((*d, t, 0, Span::DUMMY));
            }
        }
    }
    let mut held = vec![];
    carry(cx, &callers, start, &mut |_, t, _, _| held.push(t));
    held.sort_unstable_by_key(|t| t.0);
    held.dedup();
    held
}
