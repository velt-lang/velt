//! The cycle-capable classes whose cycles the collector can walk
//! (docs/internals/design/cycles.md "The collector").
//!
//! The cycle-capable set (cycles.rs) follows every strong reference. The collector follows what the
//! trace glue reports, which is less: nothing behind an `any`, an interface value or a function
//! value, and nothing of a class with a table. A class whose every cycle has such a link is never
//! freed by a collection, so tracking its objects would only cost (the map behind a
//! `Record<string, any>`, which may hold itself).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{DefId, TyId, TyKind};

use super::cycles::{Graph, Node};
use super::cycles_scc::cyclic_components;
use super::refs::RefsWalk;
use crate::lower::Cx;

impl Cx<'_> {
    /// The class hierarchies of `roots` (the cycle-capable ones, their types in `g`) with a class
    /// on a cycle of the references its objects' trace glue reports.
    pub(super) fn walked_roots(&mut self, g: &Graph, roots: &FxHashSet<DefId>) -> FxHashSet<DefId> {
        let mut nodes: Vec<TyId> = vec![];
        let mut index: FxHashMap<TyId, usize> = FxHashMap::default();
        for n in &g.nodes {
            if let Node::Ty(t) = *n {
                if self.counted(t) && self.root_in(t, roots).is_some() {
                    index.insert(t, nodes.len());
                    nodes.push(t);
                }
            }
        }
        let starts: Vec<usize> = (0..nodes.len()).collect();
        let (comps, _) = cyclic_components(&starts, &mut |v| {
            let t = nodes[v];
            let children = match self.walks(t) {
                // A walk of its own: the memo answers from the pass before.
                true => {
                    let mut w = RefsWalk::default();
                    self.walk_object_refs(None, t, &mut w);
                    w.found
                }
                false => vec![],
            };
            // A proxy's target is set as it is made, so it is an older object: proxies of proxies
            // alone close no cycle.
            let is_proxy = matches!(self.kind(t), TyKind::Adt(d, _)
                if Some(d) == self.boxing.proxy_class);
            (children.into_iter())
                .filter(|&c| !(is_proxy && c == t))
                .map(|c| {
                    *index.entry(c).or_insert_with(|| {
                        nodes.push(c);
                        nodes.len() - 1
                    })
                })
                .collect()
        });
        (comps.into_iter().flatten())
            .filter_map(|i| self.root_in(nodes[i], roots))
            .collect()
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
