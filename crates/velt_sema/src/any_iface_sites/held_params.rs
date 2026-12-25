//! The promises that generic async functions take out of values of a type parameter's type
//! (`body/expr/param_promise.rs`), as the sites instantiating their definitions make them.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{callers_of, collect, depth, MAX_DEPTH};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// Those of the places `noted` whose value may hold a promise at some instance: its type there is
/// one `holds` says yes to, or isn't known. A place no conversion is found for counts as one too.
pub(crate) fn instantiated_at(
    cx: &mut Ctx,
    noted: &FxHashSet<Span>,
    holds: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
) -> FxHashSet<Span> {
    let units = collect(cx);
    let callers = callers_of(&units);
    let mut met: FxHashSet<Span> = FxHashSet::default();
    let mut found: FxHashSet<Span> = FxHashSet::default();
    let mut needs: FxHashSet<(DefId, TyId, Span)> = FxHashSet::default();
    let mut work: Vec<(DefId, TyId, Span)> = vec![];
    for (d, u) in &units {
        for &(to, at) in u.convs.iter().filter(|c| noted.contains(&c.1)) {
            let Some(t) = cx.ty.promise_payload(to) else {
                continue;
            };
            met.insert(at);
            work.push((*d, t, at));
            // A method that is called through `any` has no site of its own: each instance of its
            // class counts.
            let owner = cx.try_fn(*d).and_then(|f| f.owner);
            work.extend(owner.map(|c| (c, t, at)));
        }
    }
    while let Some((d, t, at)) = work.pop() {
        if found.contains(&at) || !needs.insert((d, t, at)) {
            continue;
        }
        if !cx.has_type_params(t) {
            if holds(cx, t) {
                found.insert(at);
            }
            continue;
        }
        if depth(cx, t, 0) > MAX_DEPTH {
            found.insert(at);
            continue;
        }
        for (me, targs, _) in callers.get(&d).into_iter().flatten() {
            let s = match targs.is_empty() {
                true => t,
                false => cx.subst(t, targs),
            };
            // A parameter the site gives no argument for: nothing is known of it.
            let missing = |cx: &Ctx, t: TyId| match cx.ty.kind(cx.ty.core(t).unwrap_or(t)) {
                TyKind::Param(i) => *i as usize >= targs.len(),
                _ => false,
            };
            if !targs.is_empty() && missing(cx, t) {
                // Not a method's own parameter, met at an instance of its class.
                if cx.try_fn(d).is_some() {
                    found.insert(at);
                    break;
                }
                continue;
            }
            work.push((*me, s, at));
        }
    }
    found.extend(noted.difference(&met));
    found
}
