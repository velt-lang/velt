//! The cycle-capable classes whose cycles the collector can walk
//! (docs/internals/design/cycles.md "The collector").
//!
//! The cycle-capable set (cycles.rs) follows every strong reference. The collector follows what the
//! trace glue reports, which is less: nothing behind an interface value or a function value, and
//! nothing of a class with a table. A class whose every cycle has such a link is never
//! freed by a collection, so tracking its objects would only cost.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{DefId, TyId, TyKind};

use super::cycles::{Graph, Node};
use super::cycles_scc::cyclic_components;
use super::refs::Node as RefNode;
use crate::lower::Cx;

impl Cx<'_> {
    /// The class hierarchies of `roots` (the cycle-capable ones, their types in `g`) with a class
    /// on a cycle of the references its objects' trace glue reports, and whether one of those cycles
    /// goes through a dynamic value.
    pub(super) fn walked_roots(
        &mut self,
        g: &Graph,
        roots: &FxHashSet<DefId>,
    ) -> (FxHashSet<DefId>, bool) {
        let mut starts: Vec<TyId> = vec![];
        for n in &g.nodes {
            if let Node::Ty(t) = *n {
                if self.counted(t) && self.root_in(t, roots).is_some() {
                    starts.push(t);
                }
            }
        }
        let links = self.ref_links(starts, Self::walks, false);
        let mut nodes: Vec<RefNode> = vec![];
        let mut index: FxHashMap<RefNode, usize> = FxHashMap::default();
        let mut edges: Vec<Vec<usize>> = vec![];
        let mut number = |n: RefNode, edges: &mut Vec<Vec<usize>>| {
            *index.entry(n).or_insert_with(|| {
                nodes.push(n);
                edges.push(vec![]);
                nodes.len() - 1
            })
        };
        for (from, to) in links {
            let (from, to) = (number(from, &mut edges), number(to, &mut edges));
            edges[from].push(to);
        }
        let starts: Vec<usize> = (0..nodes.len()).collect();
        let (comps, _) = cyclic_components(&starts, &mut |v| std::mem::take(&mut edges[v]));
        let mut walked = FxHashSet::default();
        let mut any = false;
        for comp in comps {
            // A cycle has an object given a reference after it was made.
            let closes = (comp.iter()).any(|&i| match nodes[i] {
                RefNode::Ty(t) => self.counted(t) && !self.holds_older(t),
                RefNode::Held => false,
            });
            for i in comp.into_iter().filter(|_| closes) {
                match nodes[i] {
                    RefNode::Ty(t) if self.counted(t) => walked.extend(self.root_in(t, roots)),
                    RefNode::Ty(_) => {}
                    RefNode::Held => any = true,
                }
            }
        }
        (walked, any)
    }

    /// Does a collection trace the objects of the counted type `t`: no class with a table, whose
    /// objects are not tracked, nor a generator; and a class marked `@acyclic()` leads to no cycle.
    fn walks(&mut self, t: TyId) -> bool {
        self.traceable(t) && !self.is_generator_obj(t) && !self.acyclic_class(t)
    }

    /// The root of class type `t`'s hierarchy, when it is one of `roots`.
    pub(super) fn root_in(&self, t: TyId, roots: &FxHashSet<DefId>) -> Option<DefId> {
        match self.kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => {
                Some(self.class_root(d)).filter(|r| roots.contains(r))
            }
            _ => None,
        }
    }
}
