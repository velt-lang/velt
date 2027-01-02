//! The cycle-capable classes whose cycles the collector can walk
//! (docs/internals/design/cycles.md "The collector").
//!
//! The cycle-capable set (cycles.rs) follows every strong reference. The collector follows what the
//! trace glue reports, which is less: nothing behind a function value, and
//! nothing of a class of a hierarchy it leaves out ([`Cx::collected`]). A class whose every cycle has such a link is never
//! freed by a collection, so tracking its objects would only cost.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{AdtKind, Def, DefId, TyId, TyKind};

use super::cycles::{ClosedCycles, CycleCapable, Graph, Node};
use super::cycles_scc::cyclic_components;
use super::refs::{Link, Node as RefNode};
use crate::lower::Cx;

impl PartialEq for ClosedCycles {
    fn eq(&self, other: &Self) -> bool {
        // Every field, so that a new one is compared or said not to be.
        let read = |c: &Self| {
            c.0.as_ref()
                .map(|c| {
                    let CycleCapable {
                        walked,
                        objects,
                        cells,
                        runs_code,
                        any_walked,
                        in_cells,
                        seeded: _,
                        // No code reads these (`ClosedCycles`).
                        roots: _,
                        tys: _,
                        closures: _,
                        ifaces: _,
                        dynamics: _,
                    } = c;
                    let objects = (objects.clone(), cells.clone());
                    (
                        walked.clone(),
                        objects,
                        in_cells.clone(),
                        *runs_code,
                        *any_walked,
                    )
                })
                // Not computed: what every reader takes for a set with nothing in it.
                .unwrap_or_default()
        };
        read(self) == read(other)
    }
}

impl Eq for ClosedCycles {}

impl Cx<'_> {
    /// Of the cycle-capable blocks `out`, the classes the collector tracks, with those the version
    /// before had, and whether dropping one may run code of the program.
    pub(super) fn close_walked(&mut self, g: &Graph, out: &mut CycleCapable) {
        (out.walked, out.any_walked, out.objects, out.cells) =
            self.walked_roots(g, &out.roots, &out.tys);
        if let Some(c) = &self.boxing.cycles.0 {
            out.seeded = c.seeded.clone();
        }
        out.walked.extend(out.seeded.0.iter().copied());
        out.any_walked |= out.seeded.1;
        out.objects.extend(out.seeded.2.iter().copied());
        // One the weak core comes to now is tracked no more: the versions then differ in it.
        let seeded: Vec<TyId> = out.seeded.3.iter().copied().collect();
        out.cells
            .extend(seeded.into_iter().filter(|&t| !self.weak_cell(t)));
        out.runs_code = g.nodes.iter().any(|n| match n {
            Node::Ty(t) => match self.kind(*t) {
                TyKind::Adt(d, _) if self.is_class(*t) => {
                    out.walked.contains(&self.class_root(d)) && self.drops_dispose(*t)
                }
                _ => out.objects.contains(t) && self.drops_dispose(*t),
            },
            _ => false,
        });
        for t in out.cells.clone() {
            out.runs_code |= self.drops_dispose(t);
        }
    }

    /// The class hierarchies of `roots` (the cycle-capable ones, their types in `g`) with a class
    /// on a cycle of the references its objects' trace glue reports, at least one of which may be
    /// written once its holder is known ([`Link::later`]): the others lead to older objects. And
    /// whether one of those cycles goes through a dynamic value. And the object types of `tys`, the
    /// cycle-capable blocks of no class, on such a cycle; and the types of the captured variables whose cells
    /// are on one that none of those is on.
    pub(super) fn walked_roots(
        &mut self,
        g: &Graph,
        roots: &FxHashSet<DefId>,
        tys: &FxHashSet<TyId>,
    ) -> (FxHashSet<DefId>, bool, FxHashSet<TyId>, FxHashSet<TyId>) {
        let mut starts: Vec<TyId> = vec![];
        for n in &g.nodes {
            if let Node::Ty(t) = *n {
                if self.counted(t)
                    && (self.root_in(t, roots).is_some()
                        || tys.contains(&t) && self.boxed_candidate(t))
                {
                    starts.push(t);
                }
            }
        }
        // A cycle of closures and their variables alone has no such block: from each variable too.
        let variables = self.captured_cells();
        let links = self.ref_links((starts, &variables), Self::walks, false);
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
        let mut later: Vec<(usize, usize)> = vec![];
        for Link { from, to, later: l } in links {
            let (from, to) = (number(from, &mut edges), number(to, &mut edges));
            edges[from].push(to);
            if l {
                later.push((from, to));
            }
        }
        let starts: Vec<usize> = (0..nodes.len()).collect();
        let closed = |edges: &mut dyn FnMut(usize) -> Vec<usize>| {
            let (comps, _) = cyclic_components(&starts, edges);
            let mut comp_of: Vec<Option<usize>> = vec![None; nodes.len()];
            for (c, comp) in comps.iter().enumerate() {
                comp.iter().for_each(|&i| comp_of[i] = Some(c));
            }
            let closed: FxHashSet<usize> = (later.iter())
                .filter_map(|&(from, to)| comp_of[from].filter(|_| comp_of[from] == comp_of[to]))
                .collect();
            let all = comps.into_iter().enumerate();
            all.filter(|(c, _)| closed.contains(c))
                .flat_map(|(c, comp)| comp.into_iter().map(move |i| (c, i)))
                .collect::<Vec<(usize, usize)>>()
        };
        let mut walked = FxHashSet::default();
        let mut any = false;
        let mut objects = FxHashSet::default();
        let mut left: Vec<bool> = vec![true; nodes.len()];
        for (_, i) in closed(&mut |v| edges[v].clone()) {
            match nodes[i] {
                RefNode::Ty(t) if self.counted(t) && self.object_type(t) => {
                    objects.insert(t);
                    left[i] = false;
                }
                RefNode::Ty(t) if self.counted(t) => {
                    if let Some(root) = self.root_in(t, roots) {
                        walked.insert(root);
                        left[i] = false;
                    }
                }
                RefNode::Ty(_) | RefNode::Boxed(_) | RefNode::Below(..) => {}
                RefNode::Held => any = true,
            }
        }
        // Arrays cost more to track, as more programs share some: only those on a cycle that none of
        // the above is on, nor a dynamic value.
        for (i, n) in nodes.iter().enumerate() {
            left[i] &= *n != RefNode::Held;
        }
        let among = |left: &[bool]| {
            closed(&mut |v| match left[v] {
                true => edges[v].iter().copied().filter(|&to| left[to]).collect(),
                false => vec![],
            })
        };
        let rest = among(&left);
        for &(_, i) in &rest {
            if let RefNode::Ty(t) = nodes[i] {
                if self.counted(t) && self.tracked_array(t) {
                    objects.insert(t);
                }
            }
        }
        // And each of these goes through a variable that closures share. Its cell is released while
        // shared where an array further in (`const kept: F[][]`) is not; an array that is the
        // variable's value is then looked at itself (`FnLower::held_by_cell`).
        let rest: FxHashMap<usize, usize> = rest.into_iter().map(|(c, i)| (i, c)).collect();
        let mut cells = FxHashSet::default();
        for &(from, to) in &later {
            let (RefNode::Ty(f), RefNode::Ty(t)) = (nodes[from], nodes[to]) else {
                continue;
            };
            let within = rest.get(&from).is_some_and(|c| rest.get(&to) == Some(c));
            let value = match self.kind(t) {
                TyKind::Option(e, _) => e,
                _ => t,
            };
            let itself = objects.contains(&t) || objects.contains(&value);
            if within && !itself && self.holds_env(f) && !self.weak_cell(t) {
                cells.insert(t);
            }
        }
        (walked, any, objects, cells)
    }

    /// The types of the variables that closures share by their cells, in order.
    fn captured_cells(&mut self) -> Vec<TyId> {
        let envs: Vec<(DefId, Vec<TyId>)> = (self.facts.closure_envs.iter())
            .map(|(_, d, targs)| (*d, targs.clone()))
            .collect();
        let mut out = vec![];
        for (d, targs) in envs {
            let owned = self.env_owned(d, &targs).into_iter();
            out.extend(owned.filter(|(_, cell)| *cell).map(|(t, _)| t));
        }
        out.sort_unstable_by_key(|t| t.0);
        out.dedup();
        out
    }

    /// May the weak core come to the cell of a captured variable of type `t` (`Boxing::weak_cells`)? Its
    /// count word then has the weak core's marks, and no slot.
    fn weak_cell(&self, t: TyId) -> bool {
        let cells = self
            .boxing
            .weak_cells
            .whole(crate::lower::record::between());
        cells.binary_search_by_key(&t.0, |c| c.0).is_ok()
    }

    /// Is `t` a type the collector may track by its box?
    fn boxed_candidate(&mut self, t: TyId) -> bool {
        self.object_type(t) || self.tracked_array(t)
    }

    /// Is `t` an array type whose arrays the collector may track: each one a block of its own, never a view
    /// of another value's nor the one box of `undefined`?
    fn tracked_array(&mut self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Array(_)) && !self.array_view(t) && !self.undefined_arrays()
    }

    /// Is `t` an object type of the program's, whose objects the collector may track? Not std's own: nearly
    /// every program has some, and none makes a cycle by itself.
    fn object_type(&self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Adt(d, _)
            if matches!(self.hir.def(d), Def::Adt(a) if a.kind != AdtKind::Class && !velt_common::std_modules::is_std(&a.name)))
    }

    /// Does a collection trace the objects of the counted type `t`: no class of a hierarchy it leaves
    /// out (`Cx::collected`), nor a generator; and a class marked `@acyclic()` leads to no cycle, nor
    /// what an error keeps of a `cause` in a program that gives none.
    pub(super) fn walks(&mut self, t: TyId) -> bool {
        let no_cause = matches!(self.kind(t), TyKind::Adt(d, _) if self.no_cause(d));
        self.collected(t) && !self.is_generator_obj(t) && !self.acyclic_class(t) && !no_cause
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
        self.collected_root(self.class_root(d))
    }

    /// [`Self::collected`] of the hierarchy whose root is `root`.
    pub(in crate::lower) fn collected_root(&mut self, root: DefId) -> bool {
        crate::lower::record::answer("collected", root, |o| {
            if let Some(&known) = self.lay.collected.get(&root) {
                return known;
            }
            let all = (0..self.hir.all_defs(o).len() as u32).map(DefId);
            let mut left_out = all.filter(|&c| {
                matches!(self.hir.def(c), Def::Adt(a) if a.kind == AdtKind::Class)
                    && (self.keeps_this(c)
                        || self.marked(crate::lower::std_defs::not_there::Mark::Freezable, c))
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
