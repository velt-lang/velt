//! The classes of which an object may be in a dynamic value, as far as the types tell: what
//! `x.constructor` of an `any` may give (`crate::static_tables`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

use super::graph::{Graph, Why};
use super::{instances, types};

/// The classes of which an object may be in a dynamic value: made one, held in one, or taken or
/// given by a function or a method called on one. `None` where any may be: a value of a type
/// parameter no call tells is made dynamic.
pub(super) fn in_dynamic_values(
    cx: &mut Ctx,
    g: &Graph,
    below: &FxHashMap<DefId, Vec<DefId>>,
) -> Option<FxHashSet<DefId>> {
    let mut work: Vec<TyId> = vec![];
    let mut done = FxHashSet::default();
    for c in &g.dynamic {
        if done.insert((c.owner, c.from)) {
            work.extend(instances(cx, g, c.owner, c.from));
        }
    }
    let mut out: FxHashSet<DefId> = FxHashSet::default();
    let mut seen_types: FxHashSet<TyId> = FxHashSet::default();
    let (mut seen, mut fns) = (FxHashMap::default(), FxHashMap::default());
    if work.iter().any(|&t| types::mentions_param(cx, t)) {
        return None;
    }
    while !work.is_empty() {
        work.retain(|&t| seen_types.insert(t) && !types::mentions_param(cx, t));
        let roots: Vec<_> = (work.drain(..))
            .map(|t| (t, Why::at(Span::default())))
            .collect();
        let dynamic = &mut types::Dynamic::default();
        types::crossing_fns(cx, &roots, below, &mut seen, &mut fns, dynamic);
        for &t in fns.keys() {
            if let TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } = cx.ty.kind(t)
            {
                work.extend(params.iter().chain([ret, throws]));
            }
        }
        let mut classes: Vec<DefId> = vec![];
        for t in seen.keys() {
            if let TyKind::Adt(d, args) = cx.ty.kind(*t) {
                work.extend(args);
                classes.push(*d);
                classes.extend(below.get(d).into_iter().flatten());
            }
        }
        for d in classes {
            if out.insert(d) {
                work.extend(signatures(cx, d));
            }
        }
        work.retain(|t| !seen_types.contains(t));
    }
    Some(out)
}

/// The types the methods of class `d`, one of the program's, take and give, but for those that are
/// known per call or object: a value made dynamic there is one of the caller's.
fn signatures(cx: &Ctx, d: DefId) -> Vec<TyId> {
    let Some(a) = cx.adt(d).filter(|a| !cx.scopes[a.module].is_std) else {
        return vec![];
    };
    let mut out = vec![];
    for m in a.methods.values() {
        let Some(f) = cx.try_fn(m.def) else { continue };
        let types = f.params.iter().map(|p| p.ty).chain([f.ret]).chain(f.throws);
        out.extend(types.filter(|&t| !types::mentions_param(cx, t)));
    }
    out
}
