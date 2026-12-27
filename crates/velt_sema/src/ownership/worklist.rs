//! Scheduling of the ownership fixpoint (`super::infer`): which bodies and dispatch groups to
//! visit, and in what order.
//!
//! A body's call-site patching and inference read only the body itself, the modes of the
//! functions it calls (vtable entries and interface slots included), and the closures and
//! named functions it references. So when a function's state changes, only the bodies that
//! read it (and the dispatch groups it belongs to) are visited again — never the whole
//! program. Bodies are visited callees (and closures) first, so a mode change travels up a
//! call chain in one pass instead of one whole-program round per call level; only recursion
//! and dynamic dispatch send work back to bodies already visited.

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::hash_map::Entry;
use std::collections::BTreeSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, Expr, ExprKind as E};
use crate::visit;

use super::infer::with_body;
use super::mutation::Dispatch;
use super::patch::call_reads;

/// Pending work of the ownership fixpoint.
pub(super) struct Worklist {
    /// Bodies in visiting order (callees before the bodies that read them).
    order: Vec<DefId>,
    /// Positions (into `order`) of the bodies that read a def, the def's own body included.
    readers: FxHashMap<DefId, Vec<usize>>,
    /// The bodies that read their own def (a recursive call, a reference to themselves).
    reads_itself: FxHashSet<DefId>,
    /// Dispatch groups (`Dispatch`) that contain a def.
    groups: FxHashMap<DefId, Vec<usize>>,
    bodies: BTreeSet<usize>,
    joins: BTreeSet<usize>,
    /// Per pending group: the members that changed since its last join, or `None` when the
    /// whole group is joined again (at the start).
    changed_members: FxHashMap<usize, Option<Vec<DefId>>>,
}

impl Worklist {
    /// The bodies of `from` pending (`None`: all of `fns`) and every dispatch group, with the
    /// read dependencies of every body in `fns`.
    pub(super) fn new(
        cx: &mut Ctx,
        fns: &[DefId],
        dispatch: &Dispatch,
        from: Option<&FxHashSet<DefId>>,
    ) -> Worklist {
        let reads: Vec<Vec<DefId>> = fns.iter().map(|&d| reads_of(cx, d)).collect();
        let order = callees_first(fns, &reads, dispatch);
        let at: FxHashMap<DefId, usize> = fns.iter().copied().zip(0..).collect();
        let mut readers: FxHashMap<DefId, Vec<usize>> = FxHashMap::default();
        for (p, d) in order.iter().enumerate() {
            readers.entry(*d).or_default().push(p);
            for &r in reads[at[d]].iter().filter(|r| *r != d) {
                readers.entry(r).or_default().push(p);
            }
        }
        let reads_itself = (fns.iter().zip(&reads))
            .filter(|(d, r)| r.binary_search(d).is_ok())
            .map(|(d, _)| *d)
            .collect();
        Worklist {
            reads_itself,
            bodies: (0..order.len())
                .filter(|&p| from.is_none_or(|from| from.contains(&order[p])))
                .collect(),
            joins: (0..dispatch.len()).collect(),
            changed_members: (0..dispatch.len()).map(|g| (g, None)).collect(),
            order,
            readers,
            groups: dispatch.membership(),
        }
    }

    /// `d`'s modes, body or captures changed: revisit its readers and dispatch groups.
    pub(super) fn changed(&mut self, d: DefId) {
        self.bodies
            .extend(self.readers.get(&d).into_iter().flatten().copied());
        self.changed_groups(d);
    }

    /// `d` changed: join its dispatch groups again.
    fn changed_groups(&mut self, d: DefId) {
        for &g in self.groups.get(&d).into_iter().flatten() {
            self.joins.insert(g);
            match self.changed_members.entry(g) {
                Entry::Occupied(mut e) => {
                    if let Some(members) = e.get_mut() {
                        members.push(d);
                    }
                }
                Entry::Vacant(e) => {
                    e.insert(Some(vec![d]));
                }
            }
        }
    }

    /// Visiting `d`'s body changed it or `d`'s modes: revisit the bodies that read `d` and its
    /// dispatch groups, and `d`'s own body only when it reads itself. Otherwise a second visit
    /// reads what the first one left: the calls it patched before inferring (patching again
    /// against the same callee modes changes nothing), the same states of the defs it reads (a
    /// later change of one queues the body as their reader), and its own modes, which a visit
    /// only raises from what the body does (`mutation::apply`). A visit that turned a binding
    /// into a move (`Flip`, after `moved_roots`) is not one of these: the caller revisits it
    /// with [`Worklist::changed`]. Such second visits were a third of the fixpoint's visits in
    /// a large program (#4182).
    pub(super) fn visited_changed(&mut self, d: DefId) {
        if self.reads_itself.contains(&d) {
            return self.changed(d);
        }
        let order = &self.order;
        self.bodies.extend(
            (self.readers.get(&d).into_iter().flatten())
                .copied()
                .filter(|&p| order[p] != d),
        );
        self.changed_groups(d);
    }

    /// The next body to visit (earliest in visiting order), taken off the list.
    pub(super) fn next_body(&mut self) -> Option<DefId> {
        self.bodies.pop_first().map(|p| self.order[p])
    }

    /// The next dispatch group to join, taken off the list, with the members that changed
    /// since its last join (`None`: join it whole).
    pub(super) fn next_join(&mut self) -> Option<(usize, Option<Vec<DefId>>)> {
        let g = self.joins.pop_first()?;
        Some((g, self.changed_members.remove(&g).flatten()))
    }
}

/// The defs whose state patching and inferring `d`'s body reads, sorted and deduplicated.
fn reads_of(cx: &mut Ctx, d: DefId) -> Vec<DefId> {
    let mut reads = vec![];
    with_body(cx, d, |cx, f| {
        visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| match &e.kind {
            E::Closure(r) | E::FnRef(r, _) => reads.push(*r),
            _ => call_reads(cx, e, &mut reads),
        });
        false
    });
    reads.sort_unstable();
    reads.dedup();
    reads
}

/// `fns` in depth-first post-order over the read edges, roots in definition order: callees
/// before their callers. A call through a dispatch slot reads every method of the slot: the
/// graph has a node per dispatch group (after the `fns` nodes) with an edge to each method,
/// which keeps it linear in size however many bodies call through a slot.
fn callees_first(fns: &[DefId], reads: &[Vec<DefId>], dispatch: &Dispatch) -> Vec<DefId> {
    let n = fns.len();
    let at: FxHashMap<DefId, usize> = fns.iter().copied().zip(0..).collect();
    let slots = dispatch.slots();
    let successors = |node: usize| -> Vec<usize> {
        let Some(reads) = reads.get(node) else {
            let methods = dispatch.members(node - n);
            return methods.iter().filter_map(|m| at.get(m).copied()).collect();
        };
        let direct = reads.iter().filter_map(|r| at.get(r).copied());
        let through = reads
            .iter()
            .flat_map(|r| slots.get(r).into_iter().flatten().map(|g| n + g));
        direct.chain(through).collect()
    };
    let mut seen = vec![false; n + dispatch.len()];
    let mut order = Vec::with_capacity(n);
    for root in 0..n {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        // Iterative: call chains can be as deep as the program is long.
        let mut stack = vec![(root, successors(root), 0)];
        while let Some(top) = stack.last_mut() {
            match top.1.get(top.2).copied() {
                Some(s) => {
                    top.2 += 1;
                    if !seen[s] {
                        seen[s] = true;
                        stack.push((s, successors(s), 0));
                    }
                }
                None => {
                    if let Some(&d) = fns.get(top.0) {
                        order.push(d);
                    }
                    stack.pop();
                }
            }
        }
    }
    let schedule = crate::body_order::current();
    if !matches!(schedule, crate::body_order::Order::Forward) {
        // Keep the slots of each cycle, including cycles through dispatch nodes.
        // Reversing just the roots would miss a cycle with a single entry point.
        let graph: Vec<Vec<u32>> = (0..seen.len())
            .map(|i| successors(i).into_iter().map(|j| j as u32).collect())
            .collect();
        let (group, count) = super::components(&graph);
        let mut positions = vec![vec![]; count];
        for (i, d) in order.iter().enumerate() {
            positions[group[at[d]] as usize].push(i);
        }
        for members in positions.iter().filter(|v| v.len() > 1) {
            let mut defs: Vec<_> = members.iter().map(|&i| order[i]).collect();
            schedule.apply(&mut defs);
            for (&i, d) in members.iter().zip(defs) {
                order[i] = d;
            }
        }
    }
    order
}
