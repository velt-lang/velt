//! Where the source closes each cycle of the ownership graph, for the `perf/cycle-capable` lint
//! (docs/internals/design/cycles.md "The lint"): for each cycle-capable entry, a shortest cycle
//! through it and the edges of that cycle the source writes, a class's field or a closure's
//! capture. Computed only when asked (`LowerOptions::cycle_sites`).

use std::collections::HashSet;

use rustc_hash::FxHashMap;

use velt_sema::back_links::{FieldKey, FieldUse};
use velt_sema::closure_sites::{ClosureSites, Stored};
use velt_sema::hir::{self, DefId, LocalId, TyId, TyKind};

use super::cycles::Node;
use super::cycles_scc::cycle_through;
use crate::lower::record;
use crate::lower::Cx;
use crate::{CycleEdge, CycleSite, NoWeak};

/// Where each closure is made and what each function stores (`velt_sema::closure_sites`).
type Sites = ClosureSites;

impl Cx<'_> {
    /// Every cycle-capable entry of the program with a shortest cycle through it, as the counted
    /// types and this pass's facts stand (call it once they have settled), sorted by entry.
    pub(in crate::lower) fn cycle_sites(&mut self) -> Vec<CycleSite> {
        let (g, comps, edges) = self.cycle_graph(true);
        // What the program does with the fields `weak` may go on: read when one may.
        let mut uses: Option<FxHashMap<FieldKey, FieldUse>> = None;
        // Where each closure is made and which locals hold it: read when a capture closes a cycle.
        let mut sites: Option<Sites> = None;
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
                        self.cycle_edge(&g.nodes[i], &g.nodes[to], &mut sites)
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
                                let uses = uses.get_or_insert_with(|| {
                                    velt_sema::back_links::field_uses(
                                        hir.program(record::between()),
                                    )
                                });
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
        self.hir.weak_crossed().contains(&d)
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
        sites: &mut Option<Sites>,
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
                envs.sort_by_cached_key(|e| format!("{e:?}"));
                // The first capture of `to`'s type that closes a cycle (`f` and `g` that call each
                // other, beside `f`'s capture of a parameter `k` of their type), else the first.
                let mut first = None;
                for (_, def, targs) in envs {
                    let f = self.fn_def(def);
                    let caps: Vec<(String, TyId, &hir::Capture)> = (f.captures.iter())
                        .map(|c| (&f.body.locals[c.inner.0 as usize], c))
                        .filter(|(l, _)| !l.weak)
                        .map(|(l, c)| (l.name.clone(), l.ty, c))
                        .collect();
                    for (name, ty, cap) in caps {
                        if self.subst(ty, &targs) == target {
                            let function = self.fn_value(target);
                            let closes = self.capture_closes(sites, def, cap, function);
                            let edge = CycleEdge::Capture {
                                closure_span: f.span,
                                var: name,
                                closes,
                                function,
                            };
                            if closes {
                                return Some((edge, None));
                            }
                            first.get_or_insert(edge);
                        }
                    }
                }
                first.map(|edge| (edge, None))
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

    /// The function that declares local `l` of function `f` (followed out through the captures of
    /// the closures between), and the variable there.
    fn declaring(&self, sites: &Sites, mut f: DefId, mut l: LocalId) -> (DefId, LocalId) {
        // Each step goes to an enclosing function: as deep as closures nest.
        for _ in 0..self.hir.all_defs(record::between()).len() {
            let Some(site) = sites.closures.get(&f) else {
                break;
            };
            // A capture of a closure: the variable is one of its parent's.
            match self.fn_def(f).captures.iter().find(|c| c.inner == l) {
                Some(c) => (f, l) = (site.parent, c.outer),
                None => break,
            }
        }
        (f, l)
    }

    /// The function that declares the variable `cap` of closure `def` captures, the variable
    /// there, and the closures from `def` out to the one that function makes.
    fn declared(
        &self,
        sites: &Sites,
        def: DefId,
        cap: &hir::Capture,
    ) -> Option<(DefId, LocalId, Vec<DefId>)> {
        let parent = sites.closures.get(&def)?.parent;
        let (p, var) = self.declaring(sites, parent, cap.outer);
        let mut chain = vec![def];
        while let Some(&last) = chain.last() {
            match sites.closures.get(&last) {
                Some(s)
                    if s.parent != p
                        && chain.len() <= self.hir.all_defs(record::between()).len() =>
                {
                    chain.push(s.parent)
                }
                _ => break,
            }
        }
        Some((p, var, chain))
    }

    /// Can `cap`, a capture of closure `def`, close a cycle in the function that declares the
    /// variable (`CycleEdge::Capture::closes`)? Not for a parameter: its value is the caller's (a
    /// middleware's `next`). For a local holding a function value (`function`), only when a
    /// closure put in it captures, itself or through other locals holding closures, a local that
    /// holds `def` (two `const` arrows that call each other): a test's `afterAll` closure calling
    /// the `let stop` a `beforeAll` sets holds no closure that holds it back. For another local
    /// (an array, an object), only when `def`, or a local holding it, is put into its value
    /// (`hs.push(h)`, `o.f = () => o.n`): an emitter's `emit` reading the listeners `on` adds to
    /// is in none of them.
    fn capture_closes(
        &self,
        sites: &mut Option<Sites>,
        def: DefId,
        cap: &hir::Capture,
        function: bool,
    ) -> bool {
        let hir = self.hir;
        let sites = sites.get_or_insert_with(|| {
            velt_sema::closure_sites::closure_sites(hir.program(record::between()))
        });
        let Some((p, var, chain)) = self.declared(sites, def, cap) else {
            return false;
        };
        if (var.0 as usize) < self.fn_def(p).params.len() {
            return false;
        }
        // The locals of `p` that hold `def`, or the closure of `p` that makes it.
        let top = chain.last().copied().unwrap_or(def);
        let holders = (sites.closures.get(&top)).map_or(&[][..], |s| &s.held_by[..]);
        if !function {
            return holders.contains(&var) || self.stored_back(sites, (p, var), &chain, holders);
        }
        let (mut seen, mut stack) = (vec![var], vec![var]);
        while let Some(x) = stack.pop() {
            if holders.contains(&x) {
                return true;
            }
            let held =
                (sites.closures.iter()).filter(|(_, s)| s.parent == p && s.held_by.contains(&x));
            for (&c, _) in held {
                for c in &self.fn_def(c).captures {
                    if !seen.contains(&c.outer) {
                        seen.push(c.outer);
                        stack.push(c.outer);
                    }
                }
            }
        }
        false
    }

    /// Does some function put into the value of `target` (a function and its local) one of the
    /// closures of `chain`, or a local of that function among `holders`?
    fn stored_back(
        &self,
        sites: &Sites,
        target: (DefId, LocalId),
        chain: &[DefId],
        holders: &[LocalId],
    ) -> bool {
        (sites.stores.iter()).any(|(&f, stores)| {
            stores.iter().any(|s| {
                self.declaring(sites, f, s.into) == target
                    && match s.value {
                        Stored::Closure(c) => chain.contains(&c),
                        Stored::Local(l) => {
                            let (q, z) = self.declaring(sites, f, l);
                            q == target.0 && holders.contains(&z)
                        }
                    }
            })
        })
    }
}
