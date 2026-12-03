//! Where the source closes each cycle of the ownership graph, for the `perf/cycle-capable` lint
//! (docs/internals/design/cycles.md "The lint"): for each cycle-capable entry, a shortest cycle
//! through it and the edges of that cycle the source writes, a class's field or a closure's
//! capture. Computed only when asked (`LowerOptions::cycle_sites`).

use std::collections::HashSet;

use rustc_hash::FxHashMap;

use velt_sema::back_links::{FieldKey, FieldUse};
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::cycles::Node;
use super::cycles_scc::cycle_through;
use crate::lower::Cx;
use crate::{CycleEdge, CycleSite, NoWeak};

impl Cx<'_> {
    /// Every cycle-capable entry of the program with a shortest cycle through it, as the counted
    /// types and this pass's facts stand (call it once they have settled), sorted by entry.
    pub(in crate::lower) fn cycle_sites(&mut self) -> Vec<CycleSite> {
        let (g, comps, edges) = self.cycle_graph();
        // What the program does with the fields `weak` may go on: read when one may.
        let mut uses: Option<FxHashMap<FieldKey, FieldUse>> = None;
        // Per closure, the function that creates it: read when a capture closes a cycle.
        let mut parents: Option<FxHashMap<DefId, DefId>> = None;
        let mut out = vec![];
        for (c, comp) in comps.iter().enumerate() {
            let members: HashSet<usize> = comp.iter().copied().collect();
            for &i in comp {
                let decl = match g.nodes[i] {
                    Node::Ty(t) if !self.counted(t) => continue,
                    Node::Ty(t) => match self.kind(t) {
                        TyKind::Adt(d, _) if self.is_class(t) => Some(self.adt_def(d).span),
                        _ => None,
                    },
                    _ => None,
                };
                let path = cycle_through(i, &members, &edges);
                let mut cycle: Vec<String> =
                    path.iter().map(|&n| self.node_name(&g.nodes[n])).collect();
                // Every edge out of the entry that stays in the component closes some cycle
                // through it, not only the shortest one's (a tree's `parent` beside its
                // `children`): the lint picks among them.
                let mut written = vec![];
                for &to in edges.get(i).map_or(&[][..], |e| &e[..]) {
                    if !members.contains(&to) {
                        continue;
                    }
                    if let Some((mut e, key)) =
                        self.cycle_edge(&g.nodes[i], &g.nodes[to], &mut parents)
                    {
                        if let (
                            CycleEdge::Field {
                                weak_fix, no_fix, ..
                            },
                            Node::Ty(a),
                            Node::Ty(t),
                            Some(key),
                        ) = (&mut e, &g.nodes[i], &g.nodes[to], key)
                        {
                            if *weak_fix && self.held_back(&g, &members, &edges, *a, *t) {
                                let hir = self.hir;
                                let uses = uses
                                    .get_or_insert_with(|| velt_sema::back_links::field_uses(hir));
                                let u = uses.get(&key).cloned().unwrap_or_default();
                                *no_fix = match (u.narrowed, u.destructured) {
                                    _ if !u.back_link() => None,
                                    (Some(s), _) => Some(NoWeak::Narrowed(s)),
                                    (_, Some(s)) => Some(NoWeak::Destructured(s)),
                                    _ if self.crossed(key.0) => Some(NoWeak::Crossed),
                                    _ => None,
                                };
                                *weak_fix = u.back_link() && no_fix.is_none();
                            } else {
                                *weak_fix = false;
                            }
                        }
                        if !written.contains(&e) {
                            written.push(e);
                        }
                    }
                }
                if let Some(first) = cycle.first().cloned() {
                    cycle.push(first);
                }
                out.push(CycleSite {
                    entry: self.node_name(&g.nodes[i]),
                    component: c as u32,
                    decl,
                    cycle,
                    edges: written,
                });
            }
        }
        out.sort_by(|a, b| a.entry.cmp(&b.entry));
        out.dedup_by(|a, b| a.entry == b.entry);
        out
    }

    /// Does a value of class `d` cross to another task, a lock or a copy
    /// (`hir::Program::weak_crossed`)? A subclass's value that crosses records the class that
    /// declares the field too: the crossing check reaches it through the cycle's own fields.
    fn crossed(&self, d: DefId) -> bool {
        self.hir.weak_crossed.contains(&d)
    }

    /// Is a field of class `a` of type `target` (`B | null`) a back reference: does `B` hold `a`
    /// through an array, a map's values or a set in the same component (a tree's `children`
    /// beside its `parent`)? Only then may `weak` go on it: elsewhere the field may be the only
    /// strong reference to its target (a list's `next`, an owner's `pet`), and making it weak
    /// would free what the program still reads.
    fn held_back(
        &mut self,
        g: &super::cycles::Graph,
        members: &HashSet<usize>,
        edges: &[Vec<usize>],
        a: TyId,
        target: TyId,
    ) -> bool {
        let TyKind::Option(b, _) = self.kind(target) else {
            return false;
        };
        let Some(&bi) = g.index.get(&Node::Ty(b)) else {
            return false;
        };
        let outs: Vec<usize> = edges.get(bi).map_or(vec![], |e| e.clone());
        outs.into_iter()
            .filter(|w| members.contains(w))
            .any(|w| match g.nodes[w] {
                Node::Ty(t) => match self.kind(t) {
                    TyKind::Array(x) | TyKind::Map(_, x) => x == a,
                    TyKind::Adt(d, args) => {
                        let name = &self.adt_def(d).name;
                        let is = |n: &str| name == n || name.ends_with(&format!("::{n}"));
                        // std's `Map<K, V>` and `Set<T>` are classes: their values, by argument.
                        (is("Set") && args.first() == Some(&a))
                            || (is("Map") && args.get(1) == Some(&a))
                    }
                    _ => false,
                },
                _ => false,
            })
    }

    /// The field or capture the source writes for the edge `from -> to` of the ownership graph,
    /// if it is one: a class's own field of `to`'s type (reported at the class that declares
    /// it), or a closure's capture of `to`'s type. Other edges (an array's elements, a subclass,
    /// an interface value's implementations) are not written as such.
    fn cycle_edge(
        &mut self,
        from: &Node,
        to: &Node,
        parents: &mut Option<FxHashMap<DefId, DefId>>,
    ) -> Option<(CycleEdge, Option<FieldKey>)> {
        let &Node::Ty(target) = to else {
            return None;
        };
        match from {
            &Node::Ty(t) if self.is_class(t) => {
                let TyKind::Adt(d, _) = self.kind(t) else {
                    return None;
                };
                let tys = self.adt_field_tys(t);
                let fields = &self.adt_def(d).fields;
                let i = (tys.iter().zip(fields)).position(|(&ty, f)| ty == target && !f.weak)?;
                // Another strong field of the same type (a sibling `next` beside `parent`) may be
                // the owning one: which is the back reference, the types do not tell.
                let alike = (tys.iter().zip(fields)).filter(|(&ty, f)| ty == target && !f.weak);
                let unique = alike.count() == 1;
                let field: &hir::FieldDef = &self.adt_def(d).fields[i];
                let (name, optional, cell) = (field.name.clone(), field.optional, field.cell);
                // Inherited fields are a prefix: the field belongs to the most basic class that
                // has it.
                let mut owner = d;
                while let Some(b) = self.adt_def(owner).base {
                    match self.kind(b) {
                        TyKind::Adt(bd, _) if self.adt_def(bd).fields.len() > i => owner = bd,
                        _ => break,
                    }
                }
                let weak_fix = unique
                    && !optional
                    && !cell
                    && matches!(self.kind(target), TyKind::Option(e, _) if self.is_class(e));
                let edge = CycleEdge::Field {
                    class: self.adt_def(owner).name.to_string(),
                    class_span: self.adt_def(owner).span,
                    field: name,
                    weak_fix,
                    no_fix: None,
                };
                Some((edge, Some((owner, i as u32))))
            }
            Node::Closures(k) => {
                let mut envs: Vec<_> = (self.facts.closure_envs.iter())
                    .filter(|(key, ..)| key == k)
                    .cloned()
                    .collect();
                envs.sort_by_key(|e| format!("{e:?}"));
                for (_, def, targs) in envs {
                    let f = self.fn_def(def);
                    let caps: Vec<(String, TyId, &hir::Capture)> = (f.captures.iter())
                        .map(|c| (&f.body.locals[c.inner.0 as usize], c))
                        .filter(|(l, _)| !l.weak)
                        .map(|(l, c)| (l.name.clone(), l.ty, c))
                        .collect();
                    for (name, ty, cap) in caps {
                        if self.subst(ty, &targs) == target {
                            let edge = CycleEdge::Capture {
                                closure_span: f.span,
                                var: name,
                                local: self.captures_local(parents, def, cap),
                                function: self.fn_value(target),
                            };
                            return Some((edge, None));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// Does a value of type `t` hold a function value (`T | null` of one too)?
    fn fn_value(&mut self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Option(x, _) => self.fn_value(x),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
            _ => false,
        }
    }

    /// Is `cap`, a capture of closure `def`, one of a local `const` or `let` of the function
    /// that creates the closure (followed through the closures between), not of a parameter? A
    /// parameter's value is the caller's (a middleware's `next`): a cycle through it is not closed
    /// by this function.
    fn captures_local(
        &self,
        parents: &mut Option<FxHashMap<DefId, DefId>>,
        def: DefId,
        cap: &hir::Capture,
    ) -> bool {
        let hir = self.hir;
        let parents = parents.get_or_insert_with(|| velt_sema::back_links::closure_parents(hir));
        let (mut def, mut outer) = (def, cap.outer);
        // Each step goes to an enclosing function: as deep as closures nest.
        for _ in 0..hir.defs.len() {
            let Some(&p) = parents.get(&def) else {
                return false;
            };
            let pf = self.fn_def(p);
            // A capture of the parent closure: the variable is one of its own parent's.
            match pf.captures.iter().find(|c| c.inner == outer) {
                Some(c) => (def, outer) = (p, c.outer),
                None => return outer.0 as usize >= pf.params.len(),
            }
        }
        false
    }
}
