//! Weak-capable types (docs/internals/design/weak-refs.md, "Weak-capable types and release"):
//! the types whose objects may be weakly held, so their release takes the three-way sequence
//! that tells a weakly held object apart (rc.rs `release_weak`).
//!
//! They are the counted types of weak keys, of `WeakRef` targets and of what `weak` fields and
//! variables refer to, and every counted type reachable from a weak map's key and value types the
//! way the trace glue walks objects (glue/trace.rs): through fields, elements and payloads stored
//! inline, up to the next counted object. The weak core follows the references of the latter
//! (`Boxing::weak_graph_roots`), so their count words may carry `RC_GATED`. A target of `WeakRef`s
//! and `weak` references alone only has to leave them when it is freed: nothing is followed from it,
//! and the cycle collector may track it (`Cx::weak_ref_only`). A class in a hierarchy with a vtable is weak-capable but traced as opaque (its glue
//! is null), so nothing is reached through it. A program without `WeakMap`, `WeakSet` or
//! `WeakRef` notes no seeds and has no weak-capable types: it compiles exactly as before.

use rustc_hash::FxHashSet;

use velt_sema::hir::{DefId, TyId, TyKind};

use super::refs::RefsWalk;
use super::Boxing;
use crate::lower::record;
use crate::lower::Cx;

impl Boxing {
    /// Adds what `b` has of what [`Cx::trace_facts`] notes, in its order.
    pub(in crate::lower) fn add_traced(&mut self, b: &Boxing) {
        let o = record::between();
        let mut envs = self.env_traced.whole(o).clone();
        for (key, closures) in b.env_traced.whole(o) {
            let of = envs.entry(key.clone()).or_default();
            of.extend(closures.iter().cloned());
            of.sort_by_key(|(d, ts)| (d.0, ts.iter().map(|t| t.0).collect::<Vec<_>>()));
            of.dedup();
        }
        self.closures_traced.set(!envs.is_empty());
        self.env_traced.set(envs);
        let mut classes = self.built_classes.whole(o).clone();
        classes.extend(b.built_classes.whole(o));
        classes.sort_by_key(|t| t.0);
        classes.dedup();
        self.built_classes.set(classes);
        let mut tables = self.iface_traced.whole(o).clone();
        for (i, impls) in b.iface_traced.whole(o) {
            let of = tables.entry(*i).or_default();
            of.extend(impls);
            of.sort_by_key(|&(index, t)| (index, t.0));
            of.dedup();
        }
        self.iface_traced.set(tables);
    }
}

impl Cx<'_> {
    /// Record that values of `t` are weak keys or weak map values.
    pub(in crate::lower) fn note_weak_seed(&mut self, t: TyId) {
        self.facts.weak_seeds.insert(t);
    }

    /// Record that values of `t` are targets of `WeakRef`s or of `weak` fields and variables. One
    /// that may be a proxy leads to its `Proxy` object, which weak maps look into.
    pub(in crate::lower) fn note_weak_target(&mut self, t: TyId) {
        match self.proxiable(t) {
            true => self.note_weak_seed(t),
            false => {
                self.facts.weak_ref_seeds.insert(t);
            }
        }
    }

    /// Record that `object` is a weak key or a `WeakRef` target (issue #926).
    pub(in crate::lower) fn note_weak_object(&mut self) {
        self.facts.weak_object.set();
    }

    /// Record that dynamic values hold values of the concrete type `t` (an `any` table).
    pub(in crate::lower) fn note_dyn_type(&mut self, t: TyId) {
        self.facts.dyn_types.insert(t);
        if matches!(self.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
            self.facts.fn_held.set();
        }
    }

    /// Fill `Boxing::any_held` from the `any` tables this pass built.
    pub(super) fn close_any_held(&self, next: &mut Boxing) {
        if next.any_writes.get() || next.any_try_writes.get() {
            let roots = (self.facts.dyn_types.iter()).filter_map(|t| self.class_root_of(*t));
            next.any_held.extend(roots);
        }
    }

    /// Record that a dynamic value may hold one of the concrete type `t`: its `any` table is used, not
    /// only compared with.
    pub(in crate::lower) fn note_dyn_held(&mut self, t: TyId) {
        self.facts.dyn_held.insert(t);
    }

    /// Record that values of the concrete type `t` convert to `object` (`None`: an `any`,
    /// `unknown` or interface value does, which may hold any type).
    pub(in crate::lower) fn note_to_object(&mut self, t: Option<TyId>) {
        match t {
            Some(t) => {
                self.facts.object_types.insert(t);
            }
            None => self.facts.object_from_dyn.set(),
        }
    }

    /// Is `object` a weak key or `WeakRef` target in this program (see `Boxing::weak_object`)?
    pub(in crate::lower) fn weak_object(&self) -> bool {
        self.boxing.weak_object.get()
    }

    /// Can a dynamic value holding a `t` be a weak key: is its data pointer a counted,
    /// weak-capable object (not a box made by the conversion)?
    pub(in crate::lower) fn weak_keyable(&mut self, t: TyId) -> bool {
        (self.is_class(t) || self.boxed(t)) && self.counted(t) && self.weak_capable(t)
    }

    /// Does the program use weak references at all (are there weak-capable types)?
    pub(in crate::lower) fn has_weak(&self) -> bool {
        !self.boxing.weak.is_empty() || !self.boxing.weak_roots.is_empty()
    }

    /// Is `t` a weak-capable counted type: does its release go through the three-way sequence?
    pub(in crate::lower) fn weak_capable(&mut self, t: TyId) -> bool {
        if !self.has_weak() {
            return false;
        }
        let t = self.ph_rep(t);
        match self.kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => {
                let root = self.class_root(d);
                self.boxing.weak_roots.contains(&root)
            }
            _ => self.boxing.weak.contains(&t),
        }
    }

    /// Is the weak-capable class `t` only ever the target of `WeakRef`s and `weak` references, no
    /// weak map's key and on no way back to one? Its count word has `RC_WEAK` and no other mark.
    pub(in crate::lower) fn weak_ref_only(&mut self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        match self.kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => {
                let root = self.class_root(d);
                self.boxing.weak_roots.contains(&root)
                    && !self.boxing.weak_graph_roots.contains(&root)
            }
            _ => false,
        }
    }

    /// Does the weak core walk trace glue in this program (are there weak maps, or is `object`
    /// weakly held)?
    pub(in crate::lower) fn weak_graph(&self) -> bool {
        self.boxing.weak_graph.get()
    }

    /// Does the trace glue of the counted type `t` walk its fields itself (not a class with a
    /// vtable, whose dynamic class may have fields its static type lacks: its glue dispatches
    /// through the class table, glue/trace_dyn.rs)?
    pub(in crate::lower) fn traceable(&mut self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => !self.has_header(d),
            _ => true,
        }
    }

    /// The classes an object of class `t` (with a vtable) may be: `t` and its subclasses whose
    /// tables the program builds (`b`: the counted types; `None`: this pass's).
    pub(in crate::lower) fn hierarchy_classes(&mut self, b: Option<&Boxing>, t: TyId) -> Vec<TyId> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return vec![];
        };
        if b.is_none() {
            self.asks_early(crate::lower::late_answers::traces::Early::Hierarchy(t));
        }
        record::answer("hierarchy", t, |o| {
            let built = b.unwrap_or(&self.boxing).built_classes.whole(o).clone();
            (built.into_iter())
                .filter(|&c| {
                    c == t
                        || matches!(self.kind(c), TyKind::Adt(cd, _)
                            if self.is_class(c) && self.strict_subclass(cd, d))
                })
                .collect::<Vec<_>>()
        })
    }

    /// The concrete types of interface `i`'s implementation tables whose data is a counted object, with
    /// the tables' implementation indexes.
    pub(in crate::lower) fn iface_counted(
        &mut self,
        b: Option<&Boxing>,
        i: DefId,
    ) -> Vec<(u32, TyId)> {
        self.iface_holds(b, i, true)
    }

    /// The same whose data is none: an object of an uncounted class, or a value in the interface value's own
    /// box. What one refers to is the interface value's (glue/trace_dyn.rs).
    pub(in crate::lower) fn iface_boxed(
        &mut self,
        b: Option<&Boxing>,
        i: DefId,
    ) -> Vec<(u32, TyId)> {
        self.iface_holds(b, i, false)
    }

    /// The types of [`Self::iface_boxed`] of every interface whose boxes interface values share, in the order
    /// of their names.
    pub(in crate::lower) fn iface_boxes(&mut self) -> Vec<TyId> {
        let all: FxHashSet<TyId> = (self.facts.iface_impls.iter())
            .map(|&(_, _, t)| t)
            .collect();
        let mut out: Vec<TyId> = all.into_iter().collect();
        out.retain(|&t| !self.counted(t) && !self.is_class(t) && self.shared_dyn_box(t));
        out.sort_by_cached_key(|&t| (self.type_key(t), t.0));
        out
    }

    fn iface_holds(&mut self, b: Option<&Boxing>, i: DefId, is: bool) -> Vec<(u32, TyId)> {
        let all = (b.unwrap_or(&self.boxing).iface_traced.of(&i).cloned()).unwrap_or_default();
        (all.into_iter())
            .filter(|&(_, t)| {
                let counted = match b {
                    Some(b) => self.counted_in(b, t),
                    None => self.counted(t),
                };
                counted == is
            })
            .collect()
    }

    /// For the `Proxy` class `t`: the counted types its target is traced as (glue/trace.rs,
    /// `Boxing::proxy_traced`); none for any other type.
    pub(in crate::lower) fn proxy_traced_as(&mut self, b: Option<&Boxing>, t: TyId) -> Vec<TyId> {
        let bx = b.unwrap_or(&self.boxing);
        let is_proxy = matches!(self.kind(t), TyKind::Adt(d, _) if Some(d) == bx.proxy_class.get());
        if !is_proxy {
            return vec![];
        }
        if b.is_none() {
            self.note_reader(crate::lower::kept::About::ProxyTraced);
        }
        record::answer("proxy_traced_as", t, |o| {
            let traced = &b.unwrap_or(&self.boxing).proxy_traced;
            let cands: Vec<TyId> = traced.all(o).copied().collect();
            let mut out: Vec<TyId> = (cands.into_iter())
                .filter(|&c| self.counted_in(b.unwrap_or(&self.boxing), c) && self.traceable(c))
                .collect();
            // By name: the glue tests for them in this order, and ids follow the order the check
            // met the types in, which another way to load std changes.
            out.sort_by_cached_key(|&c| (self.type_key(c), c.0));
            out
        })
    }

    /// Display names of the weak-capable types (`VELT_DEBUG_COUNTED=1`).
    pub(in crate::lower) fn weak_names(&self) -> Vec<String> {
        let roots = self
            .boxing
            .weak_roots
            .all(record::between())
            .map(|d| match self.hir.def(*d) {
                velt_sema::hir::Def::Adt(a) => format!("class {}", a.name),
                _ => "?".into(),
            });
        let tys = self
            .boxing
            .weak
            .all(record::between())
            .map(|&t| self.type_name(t));
        let mut out: Vec<String> = roots.chain(tys).collect();
        out.sort();
        out
    }

    /// What the trace glue asks about values whose static type doesn't say what they hold, as the
    /// pass has made it so far, into `next`: the closures of each function type, and the classes and
    /// the implementations that have a table.
    pub(in crate::lower) fn trace_facts(&mut self, next: &mut Boxing) {
        next.env_traced.set(self.closures_by_key());
        let traced = !next.env_traced.whole(record::between()).is_empty();
        next.closures_traced.set(traced);
        let mut classes: Vec<TyId> = (self.facts.vtable_types.iter().copied())
            .filter(|&t| self.is_class(t))
            .collect();
        classes.sort_by_key(|t| t.0);
        next.built_classes.set(classes);
        next.iface_traced.set(self.iface_tables());
    }

    /// Fill `next`'s weak-capable types from this pass's seeds.
    pub(super) fn close_weak(&mut self, next: &mut Boxing) {
        // In a program with weak maps, the trace glue looks into the environments of the
        // closures made at each function type (glue/trace_env.rs), and every environment and
        // captured variable's cell may then be weakly held: their releases take the three-way
        // sequence (`Boxing::weak_envs`, program-wide, so no shape question depends on it).
        next.weak_graph |= !self.facts.weak_seeds.is_empty() || next.weak_object.get();
        // A collection looks through environments and cells as blocks (glue/cycle_desc.rs), whose
        // releases stay plain, and a transfer asks through them what holds a closure (std's
        // transfer_held.velt): nothing is weakly held for either.
        if next.weak_graph.get() || self.collects_cycles() || self.watches_closures() {
            self.trace_facts(next);
        } else {
            // Nor for a program that a seed says it of and that has left it (seed.rs).
            next.env_traced.set(Default::default());
            next.closures_traced.set(false);
            next.built_classes.set(vec![]);
            next.iface_traced.set(Default::default());
        }
        if next.weak_graph.get() {
            let envs = !next.env_traced.whole(record::between()).is_empty();
            next.weak_envs.set(envs);
            next.gen_types.set(self.gen_frame_types());
        }
        let mut seeds: Vec<TyId> = self.facts.weak_seeds.iter().copied().collect();
        if next.weak_object.get() {
            // Every type converted to a dynamic type may reach a weak `object` key.
            seeds.extend(next.dyn_types.all(record::between()).copied());
        }
        // One walk for all of them: what it met before is in `work` already.
        let mut walk = RefsWalk::listing_cells();
        for s in seeds {
            self.walk_refs(Some(next), s, &mut walk);
        }
        let mut work = std::mem::take(&mut walk.found);
        // Only the weak sets change below; the counted types are fixed.
        let snapshot = next.clone();
        let mut seen = FxHashSet::default();
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Adt(d, _) if self.is_class(t) => {
                    let root = self.class_root(d);
                    next.weak_roots.insert(root);
                    next.weak_graph_roots.insert(root);
                }
                _ => {
                    next.weak.insert(t);
                }
            }
            self.walk_object_refs(Some(&snapshot), t, &mut walk);
            work.append(&mut walk.found);
        }
        // The cells of the closures that walk went through: the weak core may come to them.
        let mut cells = walk.cells.take().unwrap_or_default();
        cells.sort_unstable_by_key(|t| t.0);
        cells.dedup();
        next.weak_cells.set(cells);
        // Nothing is followed from the targets of `WeakRef`s and `weak` references.
        let targets: Vec<TyId> = self.facts.weak_ref_seeds.iter().copied().collect();
        let mut walk = RefsWalk::default();
        for t in targets {
            self.walk_refs(Some(&snapshot), t, &mut walk);
        }
        for t in walk.found {
            match self.kind(t) {
                TyKind::Adt(d, _) if self.is_class(t) => {
                    let root = self.class_root(d);
                    next.weak_roots.insert(root);
                }
                _ => {
                    next.weak.insert(t);
                }
            }
        }
    }

    /// Does this pass make a closure that is reported when it reaches another task and is still
    /// held where it was made (glue/closure_left.rs)?
    fn watches_closures(&self) -> bool {
        let changes = self.hir.closure_changes();
        let mut made = self.facts.closure_envs.iter();
        made.any(|(_, d, _)| changes.get(d).is_some())
    }

    /// Does trace glue look into the environments of closures?
    pub(in crate::lower) fn traces_closures(&self) -> bool {
        self.boxing.closures_traced.get()
    }

    /// Each interface's implementation tables built in this pass, `(index, concrete type)`,
    /// sorted (so the fixed point compares equal across passes).
    fn iface_tables(&self) -> rustc_hash::FxHashMap<DefId, Vec<(u32, TyId)>> {
        let mut out: rustc_hash::FxHashMap<DefId, Vec<(u32, TyId)>> = Default::default();
        for &(i, index, t) in self.facts.iface_impls.iter() {
            out.entry(i).or_default().push((index, t));
        }
        for v in out.values_mut() {
            v.sort_by_key(|&(index, t)| (index, t.0));
            v.dedup();
        }
        out
    }
}
