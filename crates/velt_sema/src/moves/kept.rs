//! The variables a closure that doesn't escape lets an escaping closure keep (#2807): an executor
//! storing a callback holds what that callback captured, as an escaping capture does.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{Capture, DefId, LocalId};

/// Variables per function.
pub(super) type Kept = FxHashMap<DefId, FxHashSet<LocalId>>;
/// Variables of the program.
type Vars = FxHashSet<(DefId, LocalId)>;

/// Per closure: the enclosing variables it captures that an escaping closure created in it,
/// directly or through a closure created in it that doesn't escape, keeps by value (#2807).
/// - For a closure that doesn't escape (a `new Promise` executor, a callback a call only runs),
///   creating it lets them be held by one that escapes, so a later assignment to one needs a cell,
///   as after an escaping capture.
/// - For one that escapes into a local (a callback in a block's `const`), what the inner closure
///   keeps outlives that local, so leaving its block does not end the hold.
///
/// With, per function, its locals [`kept_locals`] gives.
pub(super) fn kept_captures(
    cx: &mut Ctx,
    escaping: &FxHashSet<DefId>,
    captures: &FxHashMap<DefId, Vec<Capture>>,
) -> (Kept, Kept) {
    let mut children: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (c, p) in crate::ownership::enclosing_fns_in(cx, &cx.unit_defs()) {
        children.entry(p).or_default().push(c);
    }
    let mut memo = FxHashMap::default();
    let mut out = FxHashMap::default();
    for (&d, caps) in captures {
        let inner = kept_locals(d, &children, escaping, captures, &mut memo, 0);
        let outer: FxHashSet<LocalId> = (caps.iter())
            .filter(|c| inner.contains(&c.inner))
            .map(|c| c.outer)
            .collect();
        if !outer.is_empty() {
            out.insert(d, outer);
        }
    }
    (out, memo)
}

/// Per function: the variables a cell holds whatever the function's flow says. A closure that
/// assigns a variable it captured (itself or in a closure it makes) and makes an escaping closure
/// that keeps it (`keeps`, [`kept_locals`]) may run again, and assign it after that one was made:
/// the variable is one for every closure that sees it, up to the function that declares it.
///
/// Not one a closure that may run on another thread captures (`threaded`), nor one of a
/// `for (let …)` head (`per_iteration`), of which each iteration has its own, nor a promise.
pub(super) fn rerun_cells(
    cx: &mut Ctx,
    captures: &FxHashMap<DefId, Vec<Capture>>,
    keeps: &Kept,
    (threaded, per_iteration): (&Vars, &Vars),
    assigned: &mut super::Assigned,
) -> Kept {
    let mut out = Kept::default();
    let mut parents = None;
    for (&d, keeps) in keeps.iter().filter(|(_, k)| !k.is_empty()) {
        let mine = assigned.of(cx, d);
        for cap in captures.get(&d).into_iter().flatten() {
            if !keeps.contains(&cap.inner) || !mine.contains(&cap.inner) {
                continue;
            }
            let parents = parents.get_or_insert_with(|| {
                let unit = cx.unit_defs();
                crate::ownership::enclosing_fns_in(cx, &unit)
            });
            // The variable in each function it goes through, from this one out.
            let mut path = vec![(d, cap.inner)];
            let (mut at, mut outer) = (d, Some(cap.outer));
            while let (Some(&p), Some(l)) = (parents.get(&at), outer) {
                path.push((p, l));
                let up = captures.get(&p).into_iter().flatten();
                outer = up.filter(|c| c.inner == l).map(|c| c.outer).next();
                at = p;
            }
            let one = path
                .iter()
                .all(|v| !threaded.contains(v) && !per_iteration.contains(v));
            if one && crate::ownership::boxable_local(cx, d, cap.inner) {
                for (f, l) in path {
                    out.entry(f).or_default().insert(l);
                }
            }
        }
    }
    out
}

/// The locals of function `d` that the escaping closures created in it keep by value, directly or
/// through the closures created in it that don't escape.
fn kept_locals(
    d: DefId,
    children: &FxHashMap<DefId, Vec<DefId>>,
    escaping: &FxHashSet<DefId>,
    captures: &FxHashMap<DefId, Vec<Capture>>,
    memo: &mut FxHashMap<DefId, FxHashSet<LocalId>>,
    depth: u32,
) -> FxHashSet<LocalId> {
    if let Some(s) = memo.get(&d) {
        return s.clone();
    }
    let mut out = FxHashSet::default();
    for &c in children.get(&d).into_iter().flatten() {
        let Some(caps) = captures.get(&c) else {
            continue;
        };
        let by_value = |m: crate::hir::PassMode| {
            matches!(m, crate::hir::PassMode::Owned | crate::hir::PassMode::Copy)
        };
        if escaping.contains(&c) {
            out.extend(
                caps.iter()
                    .filter(|cap| by_value(cap.mode))
                    .map(|cap| cap.outer),
            );
        } else if depth < 64 {
            let inner = kept_locals(c, children, escaping, captures, memo, depth + 1);
            out.extend(
                caps.iter()
                    .filter(|cap| inner.contains(&cap.inner))
                    .map(|cap| cap.outer),
            );
        }
    }
    memo.insert(d, out.clone());
    out
}
