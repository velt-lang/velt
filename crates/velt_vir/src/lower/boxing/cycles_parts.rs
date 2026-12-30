//! Which classes are counted for the collector's sake, though nothing shares their objects: because a
//! collection may free them as parts of others (docs/internals/design/cycles.md "What a dispose
//! sees"), or because nothing else of their cycles is an object it can track.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::cycles::{Graph, Node};
use super::cycles_keys::CycleKey;
use crate::lower::Cx;
use rustc_hash::{FxHashMap, FxHashSet};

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

    /// The classes of `alone`, uncounted ones on a cycle, whose objects a captured variable's cell
    /// owns on it (`held`): of `const a = new A(() => a.n)` nothing ever shares the object, so the cycle
    /// would be the closure's environment, the cell and the object as a part of it, and none of those
    /// is in a tracked set. Counted, the object joins one as its variable goes
    /// (`FnLower::held_by_cell`).
    pub(super) fn held_by_cells(&mut self, mut alone: Vec<TyId>, held: &CellHeld) -> Vec<TyId> {
        alone.retain(|&t| (self.root_of(t)).is_some_and(|r| held.any.contains(&r)));
        alone.retain(|&t| self.walks(t));
        alone
    }

    /// The hierarchies of the classes whose objects a cell holds on a cycle: a closure on the cycle
    /// captured the variable.
    pub(super) fn held_in_cells(
        &mut self,
        g: &Graph,
        comps: &[Vec<usize>],
        edges: &[Vec<usize>],
    ) -> CellHeld {
        let mut out = CellHeld::default();
        if comps.is_empty() {
            return out;
        }
        let mut others = FxHashSet::default();
        let envs = self.envs_in_order();
        let mut made_at: FxHashMap<&Option<CycleKey>, Vec<usize>> = FxHashMap::default();
        for (i, (key, ..)) in envs.iter().enumerate() {
            made_at.entry(key).or_default().push(i);
        }
        for comp in comps {
            // What its closures capture, by class.
            let (mut cells, mut values) = (FxHashSet::default(), FxHashSet::default());
            let keys = comp.iter().filter_map(|&i| match &g.nodes[i] {
                Node::Closures(key) => made_at.get(key),
                _ => None,
            });
            let mut own: Vec<usize> = keys.flatten().copied().collect();
            own.sort_unstable();
            #[cfg(test)]
            assert_eq!(own, asked_of_each(g, comp, &envs));
            for i in own {
                let (_, def, targs) = &envs[i];
                for (t, cell) in self.env_owned(*def, targs) {
                    let t = match self.kind(t) {
                        TyKind::Option(e, _) => e,
                        _ => t,
                    };
                    let Some(root) = self.root_of(t) else {
                        continue;
                    };
                    match cell {
                        true => cells.insert(root),
                        false => values.insert(root),
                    };
                }
            }
            if cells.is_empty() {
                continue;
            }
            others.extend(values);
            others.extend(self.held_by_objects(g, comp, edges));
            out.any.extend(cells);
        }
        out.only = out.any.difference(&others).copied().collect();
        out
    }

    /// The hierarchies of the classes that something in the component `comp` holds which is no closure.
    fn held_by_objects(&self, g: &Graph, comp: &[usize], edges: &[Vec<usize>]) -> Vec<DefId> {
        let within: FxHashSet<usize> = comp.iter().copied().collect();
        let mut back: FxHashMap<usize, Vec<usize>> = FxHashMap::default();
        for &i in comp {
            for &o in edges[i].iter().filter(|o| within.contains(o)) {
                back.entry(o).or_default().push(i);
            }
        }
        let mut out = vec![];
        for &i in comp {
            let Node::Ty(t) = g.nodes[i] else { continue };
            let Some(root) = self.root_of(t) else {
                continue;
            };
            // Through what is no block of its own: an optional value, and a class that it extends.
            let (mut work, mut seen) = (vec![i], FxHashSet::default());
            while let Some(n) = work.pop() {
                if !seen.insert(n) {
                    continue;
                }
                let extends = matches!(g.nodes[n], Node::Below(_));
                for &p in back.get(&n).into_iter().flatten() {
                    match g.nodes[p] {
                        Node::Closures(_) => {}
                        Node::Below(_) => work.push(p),
                        Node::Ty(_) if extends => work.push(p),
                        Node::Ty(o) if matches!(self.kind(o), TyKind::Option(..)) => work.push(p),
                        _ => {
                            out.push(root);
                            work.clear();
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    /// The root class of the hierarchy of the class `t`.
    pub(super) fn root_of(&self, t: TyId) -> Option<DefId> {
        match self.kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => Some(self.class_root(d)),
            _ => None,
        }
    }

    /// The closures the program makes, each with the key of the function type it was made at.
    fn envs_in_order(&self) -> Vec<Env> {
        let mut envs: Vec<Env> = self.facts.closure_envs.iter().cloned().collect();
        envs.sort_by_cached_key(|(_, d, targs)| {
            (d.0, targs.iter().map(|t| t.0).collect::<Vec<_>>())
        });
        envs
    }
}

/// A closure and the key of the function type it was made at.
type Env = (Option<CycleKey>, DefId, Vec<TyId>);

/// Class hierarchies whose objects the cells of captured variables hold on a cycle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::lower) struct CellHeld {
    pub(super) any: FxHashSet<DefId>,
    /// Those that nothing else on a cycle holds: an object of one whose count is above 1 as its variable
    /// goes is held from outside too, and the release of that holder puts it into the set
    /// (`FnLower::held_by_cell`), so a program that only adds such objects to a list has none of
    /// them in it.
    ///
    /// Not so where a closure on the cycle captures one by value or an object has a field for one. Two
    /// variables that hold one object, both captured by its closures, look like a holder outside:
    /// such a cycle stays allocated.
    pub(super) only: FxHashSet<DefId>,
}

impl CellHeld {
    /// Those of `walked`.
    pub(super) fn of(mut self, walked: &FxHashSet<DefId>) -> CellHeld {
        self.any.retain(|d| walked.contains(d));
        self.only.retain(|d| walked.contains(d));
        self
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

/// The closures of `envs` made at the key of a node of the cycle `comp`, asked of each closure and each node: what
/// [`Cx::held_in_cells`] finds by the keys, in every program the tests lower.
#[cfg(test)]
fn asked_of_each(g: &Graph, comp: &[usize], envs: &[Env]) -> Vec<usize> {
    let within = |key: &Option<CycleKey>| {
        (comp.iter()).any(|&i| matches!(&g.nodes[i], Node::Closures(k) if k == key))
    };
    (0..envs.len()).filter(|&i| within(&envs[i].0)).collect()
}
