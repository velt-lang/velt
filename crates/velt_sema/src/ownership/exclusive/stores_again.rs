//! [`Stores`] of a program in which a few functions are other than in the one they are known of, for a kept
//! check's reload (`super::again`).
//!
//! What a function may replace, and whether it runs code not known where it is called, is asked of its body and of
//! those it calls, never of its callers. So where the functions given are all that are other, with all that reach
//! one, the rest keep their answers, and these are found among themselves.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::runs_code::writes_borrowed;
use super::stores::{add, says, Call, Path, Runs, Stores, MAX_PATHS};
use crate::ctx::Ctx;
use crate::hir::DefId;

/// The functions among `kept`'s sets of those that run code not known where they are called
/// (`Ctx::runs_code`, `Ctx::reaches_writes`).
pub(super) type Reaching<'k> = (&'k FxHashSet<DefId>, &'k FxHashSet<DefId>);

/// [`super::stores::param_stores`] where the functions `reach`, with the closures of each, are those that are other
/// than in `kept`'s program and those that reach one; `ran`: what `Ctx::runs_code` and `Ctx::reaches_writes` were.
/// `None`, and `cx` as it was: over the whole program.
pub(super) fn again(
    cx: &mut Ctx,
    kept: &Rc<Stores>,
    ran: Reaching,
    reach: &[DefId],
) -> Option<Stores> {
    let mut out = Stores {
        own: reach.iter().copied().collect(),
        ..Stores::default()
    };
    let mut calls: FxHashMap<DefId, Vec<Call>> = FxHashMap::default();
    let mut runs: Vec<(DefId, Runs)> = vec![];
    for &d in reach {
        let Some(f) = cx.defs.lend(d) else {
            continue;
        };
        let (found, r, closures) = says(cx, kept, (d, &f));
        cx.defs.give(d, f);
        let passed = closures.into_iter().filter(|c| !cx.fn_info(*c).escaping);
        out.passed.extend(passed);
        runs.push((d, r));
        if let Some((own, cs)) = found {
            out.of.insert(d, own);
            calls.insert(d, cs);
        }
    }
    solve(&mut out, kept, &calls)?;
    let (runs_code, reaches) = reaching(cx, kept, ran, &runs, &out.own);
    out.runs = runs.into_iter().collect();
    for (g, bodies) in kept.generated.iter().filter(|(g, _)| out.own.contains(g)) {
        let (runs, callees) = (false, bodies.clone());
        out.runs.insert(*g, Runs { runs, callees });
    }
    out.kept = Some(kept.clone());
    (cx.runs_code, cx.reaches_writes) = (runs_code, reaches);
    Some(out)
}

/// What the functions of `out` replace through their calls, as `param_stores` finds it. `None` where so many paths
/// come together that one stands for all: which come first tells then.
fn solve(out: &mut Stores, kept: &Stores, calls: &FxHashMap<DefId, Vec<Call>>) -> Option<()> {
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (d, cs) in calls {
        for callee in cs.iter().flat_map(|c| &c.callees) {
            if out.own.contains(callee) {
                callers.entry(*callee).or_default().push(*d);
            }
        }
    }
    let mut work: Vec<DefId> = calls.keys().copied().collect();
    while let Some(d) = work.pop() {
        let Some(was) = out.of.get(&d) else {
            continue;
        };
        let mut paths = was.clone();
        let mut known = true;
        let mut changed = false;
        'calls: for c in &calls[&d] {
            for callee in &c.callees {
                let below: Option<&[Path]> = match out.own.contains(callee) {
                    true => out.of.get(callee).map(Vec::as_slice),
                    false => kept.of_fn(*callee),
                };
                let Some(below) = below else {
                    known = false;
                    break 'calls;
                };
                for at in &c.at {
                    for p in below {
                        let mut whole = at.clone().unwrap_or_default();
                        if at.is_some() {
                            whole.extend(p);
                        }
                        let full = paths.len() == MAX_PATHS && !whole.is_empty();
                        changed |= add(&mut paths, whole);
                        if full && matches!(paths.as_slice(), [p] if p.is_empty()) {
                            return None;
                        }
                    }
                }
            }
        }
        match known {
            true if !changed => continue,
            true => _ = out.of.insert(d, paths),
            false => _ = out.of.remove(&d),
        }
        work.extend(callers.get(&d).into_iter().flatten());
    }
    Some(())
}

/// `runs_code::runs_code` for the functions `own`, of which `found` says what each body runs: both sets, with those
/// of all others in `ran`.
fn reaching(
    cx: &Ctx,
    kept: &Stores,
    ran: Reaching,
    found: &[(DefId, Runs)],
    own: &FxHashSet<DefId>,
) -> (FxHashSet<DefId>, FxHashSet<DefId>) {
    let others = |set: &FxHashSet<DefId>| -> FxHashSet<DefId> {
        set.iter().copied().filter(|d| !own.contains(d)).collect()
    };
    let (mut runs, mut reaches) = (others(ran.0), others(ran.1));
    let unknown = |c: &DefId| !crate::body::lazy_std::walks(cx, *c);
    spread(&mut runs, found, |r, runs| {
        r.runs || r.callees.iter().any(|c| unknown(c) || runs.contains(c))
    });
    let writes: FxHashSet<DefId> = (found.iter().map(|(d, _)| *d))
        .filter(|d| runs.contains(d) || writes_borrowed(cx, *d))
        .collect();
    reaches.extend(writes);
    loop {
        let before = reaches.len();
        spread(&mut reaches, found, |r, reaches| {
            r.callees.iter().any(|c| reaches.contains(c))
        });
        let generated = kept.generated.iter().filter(|(g, _)| own.contains(g));
        for (g, bodies) in generated {
            if bodies.iter().any(|b| reaches.contains(b)) {
                reaches.insert(*g);
            }
        }
        if reaches.len() == before {
            return (runs, reaches);
        }
    }
}

/// Adds to `set` each of `found` that `is` one by what its body runs, until none is left.
fn spread(
    set: &mut FxHashSet<DefId>,
    found: &[(DefId, Runs)],
    is: impl Fn(&Runs, &FxHashSet<DefId>) -> bool,
) {
    let mut callers: FxHashMap<DefId, Vec<usize>> = FxHashMap::default();
    for (i, (_, r)) in found.iter().enumerate() {
        r.callees
            .iter()
            .for_each(|c| callers.entry(*c).or_default().push(i));
    }
    let mut work: Vec<usize> = (0..found.len()).collect();
    while let Some(i) = work.pop() {
        let (d, r) = &found[i];
        if !set.contains(d) && is(r, set) {
            set.insert(*d);
            work.extend(callers.get(d).into_iter().flatten());
        }
    }
}
