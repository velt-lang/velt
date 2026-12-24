//! When a settling value crosses (#379). std's `resolve` transfers the value it settles a promise
//! with only when it runs on a task other than the promise's home; on its own task the value is
//! stored there. A function runs off its task only by getting there: as a closure that crosses
//! (spawned, captured by a spawned closure, sent, shared, held by a crossing value's type), or
//! called by a call `spawn` makes. So a `transfer`'s value ([`Node::Settle`]) crosses once a
//! closure from which only direct calls reach the `transfer` crosses, and at once where something
//! else may reach it: a function used as a value, spawned, reached by dispatch, or with no direct
//! caller the graph shows.
//!
//! A module's `let` is no way off the task here: a closure kept in one and called by a spawned
//! task shares its captures, as any closure reached through module state does (one task at a time
//! uses it, under the module lock).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::DefId;

use super::graph::{Graph, Node, CROSSES};
use super::Propagation;

/// For each [`Graph::settles`] entry, the closure literals whose crossing lets its value cross,
/// or `None` when it may cross from the start.
pub(super) fn openers(cx: &Ctx, g: &Graph) -> Vec<Option<Vec<usize>>> {
    g.settles
        .iter()
        .map(|s| lits_reaching(cx, g, s.owner))
        .collect()
}

/// The closure literals from which only direct calls reach function `f`, or `None` when
/// something else may reach it.
fn lits_reaching(cx: &Ctx, g: &Graph, f: DefId) -> Option<Vec<usize>> {
    let mut lits = vec![];
    let mut seen = FxHashSet::default();
    let mut work = vec![f];
    while let Some(f) = work.pop() {
        if !seen.insert(f) {
            continue;
        }
        // A chain of callers this long says nothing a conservative answer doesn't.
        if seen.len() > 4096 {
            return None;
        }
        let closure = cx.try_fn(f).is_some_and(|i| i.kind == FnKind::Closure);
        if closure {
            // A closure runs where its value goes: its literal's node says whether it crosses.
            lits.push(*g.ids.get(&Node::Lit(f))?);
            continue;
        }
        let reached_otherwise = g.held.referenced.contains(&f)
            || g.spawned_calls.contains(&f)
            || g.dispatched.binary_search(&f).is_ok();
        if reached_otherwise {
            return None;
        }
        match g.callers.get(&f) {
            Some(cs) if !cs.is_empty() => work.extend(cs.iter().copied()),
            _ => return None,
        }
    }
    Some(lits)
}

/// For each [`Graph::dynamic`] entry that is a `throw`, the closure literals whose crossing lets
/// its function run off its task, or `None` when it may from the start: what the program throws on
/// its own task is caught there, so another task's errors don't hold it. A dispatched call runs
/// the methods it may reach, and a function nothing the graph shows calls runs on no other task.
pub(super) fn throwers(cx: &Ctx, g: &Graph) -> Vec<Option<Vec<usize>>> {
    let mut by_dispatch: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let mut unknown = vec![];
    for ((targets, ..), &caller) in g.dispatched_calls.iter().zip(&g.dispatch_callers) {
        match targets.is_empty() {
            true => unknown.push(caller),
            false => (targets.iter()).for_each(|t| by_dispatch.entry(*t).or_default().push(caller)),
        }
    }
    let mut memo: FxHashMap<DefId, Option<Vec<usize>>> = FxHashMap::default();
    (g.dynamic.iter())
        .map(|d| match d.ty {
            Some(_) => None,
            None => (memo.entry(d.owner))
                .or_insert_with(|| lits_running(cx, g, d.owner, &by_dispatch, &unknown))
                .clone(),
        })
        .collect()
}

/// The closure literals `f` may run in ([`throwers`]).
fn lits_running(
    cx: &Ctx,
    g: &Graph,
    f: DefId,
    by_dispatch: &FxHashMap<DefId, Vec<DefId>>,
    unknown: &[DefId],
) -> Option<Vec<usize>> {
    let mut lits = vec![];
    let mut seen = FxHashSet::default();
    let mut work = vec![f];
    while let Some(f) = work.pop() {
        if !seen.insert(f) {
            continue;
        }
        if cx.try_fn(f).is_some_and(|i| i.kind == FnKind::Closure) {
            lits.push(*g.ids.get(&Node::Lit(f))?);
            continue;
        }
        if g.held.referenced.contains(&f) || g.spawned_calls.contains(&f) {
            return None;
        }
        if g.dispatched.binary_search(&f).is_ok() {
            work.extend(by_dispatch.get(&f).into_iter().flatten().chain(unknown));
        }
        work.extend(g.callers.get(&f).into_iter().flatten());
    }
    Some(lits)
}

/// Lets the value of each settle whose `transfer` may now run off its task cross (`openers`, and
/// the settles opened so far in `settled`); whether one did.
pub(super) fn open(
    g: &Graph,
    openers: &[Option<Vec<usize>>],
    settled: &mut [bool],
    p: &mut Propagation,
) -> bool {
    let mut opened = false;
    for (i, s) in g.settles.iter().enumerate() {
        let open = match &openers[i] {
            None => true,
            Some(lits) => lits.iter().any(|&n| p.flags[n] & CROSSES != 0),
        };
        if open && !settled[i] {
            settled[i] = true;
            p.set(s.node, CROSSES, Some(s.why));
            opened = true;
        }
    }
    opened
}
