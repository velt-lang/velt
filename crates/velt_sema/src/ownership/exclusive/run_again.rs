//! Which closures may be run again by the code they run: a graph of what runs what, whose cycles say it,
//! for all closures at once ([`Graph`]).
//!
//! A call of a function value runs one of the program's values that fits the type of the call: the type
//! is a node of its own, between those that call through it and those that fit.

use rustc_hash::FxHashMap;

use super::fitting::fitting;
use super::reentrant::{Calls, World};
use crate::defs::FnKind;
use crate::hir::{Def, DefId, TyId};
use crate::visit_ref;

/// What is run: a function, or any function value that fits a function type.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Runs {
    Fn(DefId),
    Through(TyId),
}

/// All that some closures run, however far.
#[derive(Default)]
pub(super) struct Graph {
    nodes: FxHashMap<Runs, usize>,
    /// By node: it runs itself, or code that is not known.
    again: Vec<bool>,
    /// By node: code that is not known runs below it.
    other: Vec<bool>,
    /// By node: which of the groups that run each other it is in.
    group: Vec<usize>,
}

impl Graph {
    pub(super) fn of(w: &World, from: impl Iterator<Item = DefId>) -> Graph {
        let mut g = Graph::default();
        let mut work: Vec<Runs> = vec![];
        let mut node = |n: Runs, work: &mut Vec<Runs>| {
            let new = g.nodes.len();
            *g.nodes.entry(n).or_insert_with(|| {
                work.push(n);
                new
            })
        };
        for d in from {
            node(Runs::Fn(d), &mut work);
        }
        let mut edges: Vec<Vec<usize>> = vec![];
        // The order they are found in is the order of their numbers.
        let mut at = 0;
        while let Some(&n) = work.get(at) {
            at += 1;
            let (runs, other) = run_by(w, n);
            edges.push(runs.into_iter().map(|r| node(r, &mut work)).collect());
            g.other.push(other);
        }
        let groups = groups(&edges);
        g.group = vec![0; edges.len()];
        g.again = vec![false; edges.len()];
        // Those a group runs come before it.
        for (i, group) in groups.iter().enumerate() {
            let below = |to: &usize| g.other[*to];
            let other = group
                .iter()
                .any(|&n| g.other[n] || edges[n].iter().any(below));
            for &n in group {
                (g.group[n], g.other[n]) = (i, other);
                g.again[n] = other || group.len() > 1 || edges[n].contains(&n);
            }
        }
        g
    }

    /// May the code closure `d`, one of those these are made of, runs run it?
    pub(super) fn again(&self, d: DefId) -> bool {
        self.nodes.get(&Runs::Fn(d)).is_none_or(|n| self.again[*n])
    }

    /// May one of `runs`, which `d` runs, run it?
    pub(super) fn back(&self, d: DefId, runs: &[Runs]) -> bool {
        let Some(d) = self.nodes.get(&Runs::Fn(d)) else {
            return true;
        };
        // It is run by `d`: where it runs `d` too, the two are in one group.
        let back = |n: &usize| self.other[*n] || self.group[*n] == self.group[*d];
        (runs.iter()).any(|r| self.nodes.get(r).is_none_or(back))
    }
}

/// What `n` runs itself, and whether anything else.
fn run_by(w: &World, n: Runs) -> (Vec<Runs>, bool) {
    let (cx, stores) = (w.cx, w.stores);
    let at = match n {
        Runs::Fn(at) => at,
        Runs::Through(t) => {
            let fit = fitting(cx, stores, t);
            return (fit.into_iter().map(Runs::Fn).collect(), false);
        }
    };
    if !cx.runs_code.contains(&at) && !cx.reaches_writes.contains(&at) {
        return (vec![], false);
    }
    let (true, Some(Def::Fn(f))) = (stores.runs.contains_key(&at), &cx.defs[at.0 as usize]) else {
        return (vec![], true);
    };
    let mut calls = Calls::of(w, at, f, cx.fn_info(at).kind != FnKind::Closure);
    visit_ref::block(&f.body.block, &mut calls);
    match calls.other {
        true => (vec![], true),
        false => (calls.callees, false),
    }
}

/// The nodes of a graph in groups of those that reach each other, each after those it reaches.
fn groups(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    const NEW: usize = usize::MAX;
    let mut out: Vec<Vec<usize>> = vec![];
    // When each was come to, and the earliest still open that it reaches.
    let (mut came, mut low) = (vec![NEW; edges.len()], vec![NEW; edges.len()]);
    let mut done = vec![false; edges.len()];
    let (mut open, mut path, mut next): (Vec<usize>, Vec<(usize, usize)>, usize) =
        (vec![], vec![], 0);
    for from in 0..edges.len() {
        if came[from] == NEW {
            path.push((from, 0));
        }
        while let Some((n, i)) = path.pop() {
            if i == 0 {
                (came[n], low[n]) = (next, next);
                next += 1;
                open.push(n);
            }
            if let Some(&to) = edges[n].get(i) {
                path.push((n, i + 1));
                match came[to] {
                    NEW => path.push((to, 0)),
                    at if !done[to] => low[n] = low[n].min(at),
                    _ => {}
                }
                continue;
            }
            if let Some(&(up, _)) = path.last() {
                low[up] = low[up].min(low[n]);
            }
            if low[n] == came[n] {
                let first = open.iter().rposition(|x| *x == n).unwrap_or(0);
                let group = open.split_off(first);
                group.iter().for_each(|x| done[*x] = true);
                out.push(group);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::groups;

    #[test]
    fn groups_come_after_those_they_reach() {
        // 0 -> 1 -> 2 -> 1, 2 -> 3, 4 -> 0, 4 -> 4
        let edges = [vec![1], vec![2], vec![1, 3], vec![], vec![0, 4]];
        assert_eq!(groups(&edges), [vec![3], vec![1, 2], vec![0], vec![4]]);
    }

    #[test]
    fn a_way_back_past_several_makes_one_group() {
        // 0 -> 1 -> 2 -> 3 -> 0, and 1 -> 3
        let edges = [vec![1], vec![2, 3], vec![3], vec![0]];
        assert_eq!(groups(&edges), [vec![0, 1, 2, 3]]);
    }
}
