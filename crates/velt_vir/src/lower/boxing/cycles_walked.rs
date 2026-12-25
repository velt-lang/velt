//! The cycle-capable classes whose cycles the collector can walk
//! (docs/internals/design/cycles.md "The collector").
//!
//! The cycle-capable set (cycles.rs) follows every strong reference. The collector follows what the
//! trace glue reports, which is less: nothing behind a function value, and
//! nothing of a class of a hierarchy it leaves out ([`Cx::collected`]). A class whose every cycle has such a link is never
//! freed by a collection, so tracking its objects would only cost.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{AdtKind, Def, DefId, TyId, TyKind};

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
    ) -> (FxHashSet<DefId>, FxHashSet<TyId>, bool) {
        let mut starts: Vec<TyId> = vec![];
        for n in &g.nodes {
            if let Node::Ty(t) = *n {
                if self.counted(t) && (self.root_in(t, roots).is_some() || self.trackable_box(t)) {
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
        let all = edges.clone();
        let (comps, _) = cyclic_components(&starts, &mut |v| std::mem::take(&mut edges[v]));
        let mut walked = FxHashSet::default();
        let (mut boxes, mut any) = (FxHashSet::default(), false);
        for i in comps.into_iter().flatten() {
            match nodes[i] {
                RefNode::Ty(t) if self.counted(t) => walked.extend(self.root_in(t, roots)),
                RefNode::Ty(_) => {}
                RefNode::Held => any = true,
            }
        }
        // A cycle through an object of a tracked class is found by that object: a box is tracked for
        // the cycles that have none, so that a graph of class objects pays nothing for its arrays.
        let mut of_class = vec![];
        for n in &nodes {
            of_class.push(match *n {
                RefNode::Ty(t) => self.root_in(t, roots).is_some_and(|r| walked.contains(&r)),
                RefNode::Held => false,
            });
        }
        let starts: Vec<usize> = starts.into_iter().filter(|&v| !of_class[v]).collect();
        let (own, _) = cyclic_components(&starts, &mut |v| {
            (all[v].iter().copied()).filter(|&t| !of_class[t]).collect()
        });
        for c in own {
            let of: Vec<RefNode> = c.iter().map(|&i| nodes[i]).collect();
            if !self.links_later(&of) {
                continue;
            }
            for n in of {
                if let RefNode::Ty(t) = n {
                    if self.trackable_box(t) {
                        boxes.insert(self.ph_rep(t));
                    }
                }
            }
        }
        (walked, boxes, any)
    }

    /// May code close a cycle through the types `of`, which lead to one another? A literal's fields
    /// are given values that exist already, so one of its links is written after the objects were
    /// made: into a field of an object type, where the program gives such a field another value at all
    /// (`Cx::field_assigned`). A class's constructor, an array's elements and a dynamic value are not looked into: they may.
    fn links_later(&mut self, of: &[RefNode]) -> bool {
        for n in of {
            let RefNode::Ty(t) = *n else {
                return true;
            };
            match self.kind(t) {
                TyKind::Adt(d, _)
                    if !self.is_class(t) && matches!(self.hir.def(d), Def::Adt(_)) =>
                {
                    let tys = self.adt_field_tys(t);
                    for (i, f) in tys.into_iter().enumerate() {
                        if self.refers(f)
                            && self.field_assigned(t, i as u32)
                            && (self.boxing.any_writes.get()
                                || self.has_proxies()
                                || self.object_field_assigned(d, i as u32))
                        {
                            return true;
                        }
                    }
                }
                TyKind::Adt(..) | TyKind::Array(_) => return true,
                _ => {}
            }
        }
        false
    }

    /// Can the boxes of the array or object type `t` be tracked: no view, whose object is another, nor the
    /// block behind a shaped record, nor one with a dispose, which the last release runs with the drop
    /// of the fields?
    fn trackable_box(&mut self, t: TyId) -> bool {
        let d = match self.kind(t) {
            TyKind::Adt(d, _) => d,
            // Not where the one `undefined` array may be a value of the type, whose count is no count.
            TyKind::Array(_) => {
                return self.boxed(t)
                    && !self.array_view(t)
                    && !self.undefined_arrays()
                    && !self.weak_capable(t);
            }
            _ => return false,
        };
        matches!(self.hir.def(d), Def::Adt(a) if a.kind != AdtKind::Class)
            && self.boxed(t)
            && !self.tuple_view(t)
            && !self.record_view(t)
            && !self.is_record_shaped(t)
            && !self.weak_capable(t)
            && self.dispose_of(d).is_none()
    }

    /// Does a collection trace the objects of the counted type `t`: no class of a hierarchy it leaves
    /// out (`Cx::collected`), nor a generator; and a class marked `@acyclic()` leads to no cycle.
    fn walks(&mut self, t: TyId) -> bool {
        self.collected(t) && !self.is_generator_obj(t) && !self.acyclic_class(t)
    }

    /// Can a collection take the objects of the counted type `ty`: the fields of one of a class with
    /// a table are its own class's, which its table says (glue/trace_dyn.rs). Asked of the whole
    /// hierarchy, as a release through a base class may release an object of any class of it. Not
    /// yet one with a class whose dispose may keep `this` (its object then has another table,
    /// glue/dispose_keeps.rs), nor one with a freezable class.
    pub(in crate::lower) fn collected(&mut self, ty: TyId) -> bool {
        if self.traceable(ty) {
            return true;
        }
        let TyKind::Adt(d, _) = self.kind(ty) else {
            return true;
        };
        let root = self.class_root(d);
        crate::lower::record::answer("collected", root, || {
            if let Some(&known) = self.lay.collected.get(&root) {
                return known;
            }
            let all = (0..self.hir.all_defs().len() as u32).map(DefId);
            let mut left_out = all.filter(|&c| {
                matches!(self.hir.def(c), Def::Adt(a) if a.kind == AdtKind::Class)
                    && (self.keeps_this(c) || self.hir.freezable().contains(&c))
            });
            let collected = !left_out.any(|c| self.class_root(c) == root);
            self.lay.collected.insert(root, collected);
            collected
        })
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
