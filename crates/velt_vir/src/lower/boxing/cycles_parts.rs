//! Which classes are counted because a cycle collection may free their objects as parts of others
//! (docs/internals/design/cycles.md "What a dispose sees").

use velt_sema::hir::{DefId, TyId, TyKind};

use super::cycles::{Graph, Node};
use crate::lower::Cx;
use rustc_hash::FxHashSet;

impl Cx<'_> {
    /// The uncounted classes with a `[Symbol.dispose]()` on a path from a class of the hierarchies
    /// `walked`, whose cycles the collector frees, to one (the same or another). Such an object is a part of its owner, and its hook would run
    /// as the collector drops the owner's fields, where it could still reach objects of the garbage
    /// whose fields are gone. Counted, it is an object of its own: on a cycle, a member of the
    /// garbage, whose hook runs before any field is dropped; elsewhere, or of a class the collector
    /// doesn't track, a reference from outside to what it refers to.
    pub(super) fn disposed_parts(
        &self,
        g: &Graph,
        walked: &FxHashSet<DefId>,
        edges: &[Vec<usize>],
    ) -> Vec<TyId> {
        let parts: Vec<(usize, TyId)> = (g.nodes.iter().enumerate())
            .filter_map(|(i, n)| match n {
                Node::Ty(t) if self.is_class(*t) && !self.counted(*t) => Some((i, *t)),
                _ => None,
            })
            .filter(
                |&(_, t)| matches!(self.kind(t), TyKind::Adt(d, _) if self.dispose_of(d).is_some()),
            )
            .collect();
        if parts.is_empty() {
            return vec![];
        }
        let from: Vec<usize> = (0..g.nodes.len())
            .filter(|&i| {
                matches!(g.nodes[i], Node::Ty(t) if self.counted(t)
                    && self.root_in(t, walked).is_some())
            })
            .collect();
        let mut back = vec![vec![]; edges.len()];
        for (i, out) in edges.iter().enumerate() {
            for &o in out {
                back[o].push(i);
            }
        }
        let (below, above) = (reached(&from, edges), reached(&from, &back));
        (parts.into_iter())
            .filter(|(i, _)| below[*i] && above[*i])
            .map(|(_, t)| t)
            .collect()
    }
}

/// The nodes `edges` lead to from `from`, those included.
fn reached(from: &[usize], edges: &[Vec<usize>]) -> Vec<bool> {
    let mut seen = vec![false; edges.len()];
    let mut work = from.to_vec();
    while let Some(i) = work.pop() {
        if !std::mem::replace(&mut seen[i], true) {
            work.extend(edges[i].iter().copied());
        }
    }
    seen
}
