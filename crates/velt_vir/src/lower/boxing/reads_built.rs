//! `RwLock` reads that build objects the cycle collector tracks around what the lock holds.
//!
//! A reader doesn't count the store's objects it refers to (locks.rs). An object of a tracked
//! class (`Cx::tracked_class`) that it makes and links into a cycle outlives the read: the
//! collector would find it later, when other readers and writers are at the store, and give back
//! the references of its fields, which nothing counted. So where code of a `read` callback makes an
//! object of such a class, and one may hold a counted object of the lock's value, no object joins a
//! tracked set during that `read`, as during a `write` (std's `cycleLocked`,
//! docs/internals/design/cycles.md). Nor does the cell of a variable that closures a reader makes
//! share, which is tracked where they close a ring: an environment holds what the closure captured of
//! the store uncounted too. Every other `read` is as in a program without the collector.

use rustc_hash::FxHashSet;

use velt_sema::hir::{DefId, TyId};

use super::cycles::CycleCapable;
use super::cycles::Node;
use crate::lower::{record, Cx, FnLower, LkMode};
use crate::vir::Callee;

impl FnLower<'_, '_> {
    /// Record that this function's code makes an object or a list of type `ty`, or the cell of a captured
    /// variable of type `ty`, when it may run in read mode.
    pub(in crate::lower) fn note_made_in_read(&mut self, ty: TyId) {
        let made = match self.mode {
            _ if self.dead() => return,
            LkMode::Plain => return,
            LkMode::Read | LkMode::Deferred => &mut self.cx.facts.made_in_read,
            LkMode::Checked => &mut self.cx.facts.made_asked,
        };
        made.insert(ty);
    }

    /// Record that this function makes a generator of `def`. Its body asks for the mode at each step
    /// where a `read` may run it: always but as the loop (`in_loop`) of code that no `read` runs.
    pub(in crate::lower) fn note_generator(&mut self, def: DefId, in_loop: bool) {
        if !in_loop && !self.dead() && self.cx.has_lock_set() {
            self.cx.facts.gens_ask.insert(def);
        }
    }

    /// Record that this function calls `callee`, when it runs in read mode and that may be code of
    /// the program that asks its mode. One through a pointer notes itself (`FnLower::call`); std's
    /// own, to the glue of what it holds (`header_call`), runs none in a `read`.
    pub(in crate::lower) fn note_read_asks(&mut self, callee: &Callee) {
        let asks = matches!(callee, Callee::Func(f) if self.cx.asks_mode.contains(f));
        if asks && matches!(self.mode, LkMode::Read | LkMode::Deferred) {
            self.cx.facts.read_asks.set();
        }
    }
}

impl Cx<'_> {
    /// Does the body of generator `def` ask for the mode ([`FnLower::note_generator`])?
    pub(in crate::lower) fn generator_asks(&self, def: DefId) -> bool {
        self.boxing.gens_ask.contains(&def)
    }

    /// Do readers of an `RwLock` of `v` build tracked objects around what it holds (module docs)?
    pub(in crate::lower) fn read_builds(&self, v: TyId) -> bool {
        self.boxing.lock_builds.contains(&self.ph_rep(v))
    }

    /// The value types of the locks with such readers, as the counted types stand and with the
    /// cycle-capable classes `cycles`.
    pub(super) fn reads_built(&mut self, cycles: &CycleCapable) -> Vec<TyId> {
        let values: Vec<TyId> = (self.boxing.lock_values.all(record::between()).copied())
            .filter(|v| !self.boxing.lock_exclusive.contains(v))
            .collect();
        if values.is_empty() {
            return vec![];
        }
        let mut made: Vec<TyId> = self.facts.made_in_read.iter().copied().collect();
        // Code that asks its mode may run in a `read` that calls such code (a generator's body), or
        // any through a pointer.
        if self.facts.read_asks.get() {
            made.extend(self.facts.made_asked.iter().copied());
        }
        // A cell is tracked for a ring of closures, whose environments may hold what any closure captured.
        let cell = made.iter().any(|t| cycles.cells.contains(t));
        made.retain(|&t| {
            let tracked = self.root_in(t, &cycles.walked).is_some() || cycles.objects.contains(&t);
            tracked && !self.lock_counted(t)
        });
        if made.is_empty() && !cell {
            return vec![];
        }
        let mark = self.unreduced.len();
        let (g, _, edges) = self.cycle_graph(false);
        self.unreduced.truncate(mark);
        let mut held: Vec<usize> = (made.iter())
            .filter_map(|&t| g.index.get(&Node::Ty(t)).copied())
            .collect();
        if cell {
            held.extend((0..g.nodes.len()).filter(|&n| matches!(g.nodes[n], Node::Closures(_))));
        }
        let mut seen: FxHashSet<usize> = held.iter().copied().collect();
        while let Some(n) = held.pop() {
            held.extend(edges[n].iter().copied().filter(|&m| seen.insert(m)));
        }
        let boxing = self.boxing.clone();
        let mut builds = vec![];
        for v in values {
            let (mut roots, mut boxes) = (FxHashSet::default(), FxHashSet::default());
            self.lock_reach(&boxing, v, &mut roots, &mut boxes);
            let holds = (seen.iter()).any(|&n| match g.nodes[n] {
                Node::Ty(t) => boxes.contains(&t) || self.root_in(t, &roots).is_some(),
                _ => false,
            });
            if holds {
                builds.push(v);
            }
        }
        builds
    }
}
