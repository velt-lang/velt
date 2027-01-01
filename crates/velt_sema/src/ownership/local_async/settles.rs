//! When a settling value crosses (#379). std's `resolve` transfers the value it settles a promise
//! with only when it runs on a task other than the promise's home; on its own task the value is
//! stored there. A function runs off its task only by getting there: as a closure that crosses
//! (spawned, captured by a spawned closure, sent, shared, held by a crossing value's type), or
//! called by a call `spawn` makes. So a `transfer`'s value ([`Node::Settle`]) crosses once a
//! closure from which only direct calls reach the `transfer` crosses, and at once where something
//! else may reach it: a function used as a value, spawned, reached by dispatch, or with no direct
//! caller the graph shows.
//!
//! std makes the `resolve` of every promise with one closure, a `(value: T) => void`, and so with
//! `reject`. Where one crosses by its type (a field or an element of a crossing value: a table
//! std shares holds the `resolve` of a `Promise<void>`), it is the one of that `T`: the values that
//! settle a promise of another type stay ([`Propagation::settle_by_type`]).
//!
//! A module's `let` is no way off the task here: a closure kept in one and called by a spawned
//! task shares its captures, as any closure reached through module state does (one task at a time
//! uses it, under the module lock).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId, TyId};

use super::graph::{Boundary, Graph, Node, Why, CROSSES};
use super::why::heap_reaches;
use super::{lit_matches, outermost, types, Propagation};

/// Which types a closure that settles a promise crosses as.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum As {
    /// One of these function types: none while it doesn't cross.
    These(Vec<TyId>),
    /// Not known: along the graph, or in a value that may carry any closure.
    Any,
}

/// The closures among `openers`, by their literal's node, none of which crosses yet.
pub(super) fn literals(openers: &[Option<Vec<usize>>]) -> FxHashMap<usize, As> {
    (openers.iter().flatten().flatten())
        .map(|&n| (n, As::These(vec![])))
        .collect()
}

impl Propagation {
    /// Notes which of the crossing function types `fns` each closure that settles a promise may be,
    /// by what its type is in its function's instantiations (`lit_insts`, by function and type).
    /// Whether one crosses as more types than before.
    pub(super) fn settle_by_type(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        fns: &FxHashMap<TyId, Why>,
        lit_insts: &FxHashMap<(DefId, TyId), Vec<TyId>>,
    ) -> bool {
        let mut grew = std::mem::take(&mut self.settlers_grew);
        let mut settlers = std::mem::take(&mut self.settlers);
        for (&n, at) in settlers.iter_mut() {
            let (Node::Lit(c), As::These(had)) = (g.nodes[n], &*at) else {
                continue;
            };
            if self.flags[n] & CROSSES == 0 {
                continue;
            }
            let sync = matches!(&cx.defs[c.0 as usize], Some(Def::Fn(f)) if !f.is_async);
            let wrapped = cx.callback_wrappers.get(&c).copied();
            let own = [g.tys[n]];
            let insts = lit_insts.get(&(outermost(g, c), g.tys[n]));
            let insts = insts
                .filter(|i| !i.is_empty())
                .map_or(&own[..], |i| i.as_slice());
            let mut now: Vec<TyId> = (fns.iter())
                .filter(|(t, w)| {
                    heap_reaches(cx, w, c)
                        && insts
                            .iter()
                            .any(|l| lit_matches(cx, wrapped, sync, *l, **t))
                })
                .map(|(t, _)| *t)
                .collect();
            now.sort_by_key(|t| t.0);
            // One that crosses for no type found here does so for a reason not known here.
            let wild = self.wild.iter().any(|w| heap_reaches(cx, w, c));
            if wild || now.is_empty() {
                *at = As::Any;
                grew.push(n);
            } else if now != *had {
                *at = As::These(now);
                grew.push(n);
            }
        }
        self.settlers = settlers;
        for &n in &grew {
            // Both typed calls and calls through an `any` left out by `settles_here`
            // are looked at again.
            self.crossing += 1;
            let Node::Lit(c) = g.nodes[n] else { continue };
            if let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] {
                let params = f.params.iter().skip(f.captures.len());
                let params = params.filter_map(|p| g.ids.get(&Node::Local(c, p.local)));
                for &i in params.filter(|&&i| self.flags[i] & CROSSES != 0) {
                    self.work.push((i, CROSSES));
                }
            }
        }
        !grew.is_empty()
    }

    /// Does what a call of the closure literal `n`, as a value of type `ty`, passes to its parameter
    /// `param` stay on its task: the parameter crosses as what settles a promise, and the closure
    /// crosses only as other types?
    pub(super) fn settles_here(&self, cx: &Ctx, n: usize, param: usize, ty: TyId) -> bool {
        let settles = self.why[param].is_some_and(|w| w.boundary == Boundary::Settle);
        match self.settlers.get(&n) {
            Some(As::These(at)) if settles => !at.iter().any(|t| types::may_be(cx, ty, *t)),
            _ => false,
        }
    }

    /// [`Self::settles_here`] of the argument node `from` that flows into the parameter `to`
    /// (`graph::wire`).
    pub(super) fn stays_wired(&self, cx: &Ctx, g: &Graph, from: usize, to: usize) -> bool {
        let (Node::Arg(call, _), Node::Local(c, _)) = (g.nodes[from], g.nodes[to]) else {
            return false;
        };
        let lit = g.ids.get(&Node::Lit(c));
        lit.is_some_and(|&n| self.settles_here(cx, n, to, g.indirect[call as usize].ty))
    }
}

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

/// How far a settle's value was let cross ([`open`]).
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(super) enum Opened {
    No,
    /// Only closures that cross for a reason kept in std (`Why::kept`) reach its `transfer`: the
    /// value crosses in std, for a reason kept there too.
    Kept,
    Yes,
}

/// Lets the value of each settle whose `transfer` may now run off its task cross (`openers`, and
/// the settles opened so far in `settled`); whether one did. A closure of std's that crosses only
/// because a function std shares has its shape (`Why::kept`) says nothing of the promises the
/// program settles: its settle opens for std alone.
pub(super) fn open(
    g: &Graph,
    openers: &[Option<Vec<usize>>],
    settled: &mut [Opened],
    p: &mut Propagation,
) -> bool {
    let mut opened = false;
    for (i, s) in g.settles.iter().enumerate() {
        let crosses = |n: usize| p.flags[n] & CROSSES != 0;
        let kept = |n: usize| p.why[n].is_some_and(|w| w.kept);
        let now = match &openers[i] {
            None => Opened::Yes,
            Some(lits) if lits.iter().any(|&n| crosses(n) && !kept(n)) => Opened::Yes,
            Some(lits) if lits.iter().any(|&n| crosses(n)) => Opened::Kept,
            Some(_) => Opened::No,
        };
        if now > settled[i] {
            settled[i] = now;
            let why = Why {
                kept: now == Opened::Kept && s.why.std,
                ..s.why
            };
            p.set(s.node, CROSSES, Some(why));
            opened = true;
        }
    }
    opened
}
