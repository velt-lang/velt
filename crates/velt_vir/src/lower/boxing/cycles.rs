//! Cycle-capable types (docs/internals/design/cycles.md "Cycle-capable types"): the counted
//! blocks that may be part of a reference cycle, the only ones the cycle collector will look at.
//!
//! A cycle needs an object with two owners, so it contains at least one counted block: an
//! object of a counted type, or one of the blocks counted whatever their type (closure
//! environments on the heap, the cells of captured variables, the boxes interface values share
//! their data in). A uniquely owned object may sit on a cycle's path (a counted `A` owns an
//! uncounted `U` that refers back to `A`), so the walk goes through every type, counted or not.
//!
//! An edge `A -> B` means "a value of `A` may own a strong reference to a value of `B`". What a
//! function value, an interface value or a class with subclasses holds is not in its static
//! type, so those edges go to what the pass built:
//! - a function value to the environments of the closures made at its function type (the key,
//!   cycles_keys.rs), and to those of the generic closures; an environment to what it captures;
//! - an interface value to the types its implementation tables were built for, and to the
//!   interfaces converted to it, per instantiation: a value of `I<A>` holds only what was
//!   converted to `I<A>` (an implementation is of one instantiation, fixed by its type), so a
//!   value of `I<A>` that holds an `I<B>` closes no cycle unless an `I<B>` reaches back; an
//!   `any`, `unknown` or `object` to the types `any` tables were built for, every instantiation
//!   of the interfaces converted to `any`, and the generic closures;
//! - a class with subclasses to every built subclass (strict: "is a" is not "owns");
//! - a generator object to the locals of the generator functions made at its class type (its
//!   state follows the class's fields);
//! - in a program that writes properties of functions through `any`, an environment to the
//!   dynamic values (its properties, which it owns).
//!
//! A `shared<T>` is a copy with an atomic count (out of scope), and a weak collection's entries
//! are the runtime's (its own fields and a subclass's are not), but a weak map's entry keeps its
//! value while its key lives: the ephemeron edge `K -> V`, from every type a key may be (a
//! subclass of a class key, the implementations behind an interface key, the concrete types
//! behind an `object` or `any` key).
//!
//! A counted block is cycle-capable when it lies on a cycle of that graph (cycles_scc.rs).
//! Classes are decided per hierarchy, by root class, as counting is. Every build records the
//! facts, and a pass computes the set when it closes (`Boxing::cycles`) in the builds that ask
//! for it, so the next pass's code can depend on it, as on the counted types; nothing in code
//! generation reads it yet, so only `VELT_DEBUG_COUNTED=1`, which prints it with the cycles
//! behind it, and the `perf/cycle-capable` lint, which reads its components (cycles_lint.rs),
//! ask (`ClosedCycles`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::expansive_types::{mentions_one, unused_endless};
use velt_sema::hir::{DefId, TyId, TyKind};

use super::cycles_keys::CycleKey;
use super::cycles_parts::CellHeld;
use super::cycles_scc::{cycle_through, cyclic_components};
use crate::lower::closure::fn_wrappers::Wrapper;
use crate::lower::{ice, Cx};

/// A node of the ownership graph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Node {
    Ty(TyId),
    /// The environments of the closures made at a function type of this key (`None`: the
    /// generic closures, whose own type is not a function type of fixed types).
    Closures(Option<CycleKey>),
    /// The value of an interface value of this interface type (`Dyn(d, args)`: one
    /// instantiation).
    Iface(TyId),
    /// The value of an `any`, `unknown` or `object`.
    Dynamics,
    /// An object of any built class that extends this one, for every instantiation of it: each
    /// may be one of the same classes. Not where cycles are shown ([`Cx::cycle_graph`]).
    Below(DefId),
}

/// The cycle-capable blocks of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::lower) struct CycleCapable {
    /// Class hierarchies, by root class.
    pub(in crate::lower) roots: FxHashSet<DefId>,
    /// Those of `roots` on a cycle the collector can walk (cycles_walked.rs): the ones it tracks.
    pub(in crate::lower) walked: FxHashSet<DefId>,
    /// The object types whose objects are on such a cycle: tracked as classes are.
    pub(in crate::lower) objects: FxHashSet<TyId>,
    /// Those of `walked` whose objects a captured variable's cell holds on a cycle (`Cx::cells_hold`).
    pub(in crate::lower) in_cells: CellHeld,
    /// What an `any` or `unknown` holds is on such a cycle: the trace glue looks into dynamic values
    /// (`Cx::traces_any`), and every `any` table says how (weak_object.rs).
    pub(in crate::lower) any_walked: bool,
    /// Those of `walked`, and whether `any_walked`, only as the version before had them (seed.rs):
    /// its objects are on the collector's lists, and only code that knows takes them off. And the object
    /// types of `objects` that it had.
    pub(in crate::lower) seeded: (FxHashSet<DefId>, bool, FxHashSet<TyId>),
    /// Dropping an object of one of `walked` may run code of the program (`Cx::drops_dispose`): so
    /// may a collection, whichever objects it is about.
    pub(in crate::lower) runs_code: bool,
    /// Other counted types: arrays, object types, boxed values.
    pub(in crate::lower) tys: FxHashSet<TyId>,
    /// The closure environments (and their captured variables' cells), by key.
    pub(in crate::lower) closures: FxHashSet<Option<CycleKey>>,
    /// The boxes the values of these interfaces keep their data in.
    pub(in crate::lower) ifaces: FxHashSet<DefId>,
    /// The boxes dynamic values keep their data in.
    pub(in crate::lower) dynamics: bool,
}

/// The cycle-capable blocks as the last pass closed them (`Boxing::cycles`), or `None` in a
/// build that doesn't ask for them. The allocation, release and free of a tracked class read its
/// walked hierarchies (`Cx::tracked_class`), so a change of those reruns the pass, as a changed
/// counted set does (docs/internals/design/cycles.md "The collector"). So does whether a collection
/// may run code of the program (`Cx::new_may_run_code`; compared in cycles_walked.rs). The other blocks are
/// compared as equal: no code reads them, and the types, closures and interfaces a pass reaches
/// may differ from the last one's without changing a release (a program with a regex took two
/// passes more).
///
/// A pass computes them when the program has the collector (`Cx::collects_cycles`), and for the
/// cycle report and the `perf/cycle-capable` lint (`Cx::cycle_facts`): the analysis walks every
/// type of the program, which a program without the collector doesn't pay (with it, lowering
/// takes 1.3% more instructions at 10k and at 100k lines: the build-speed yardstick, #5278). The
/// facts it reads are recorded on every build all the same, so the set is the same whenever it is
/// computed.
#[derive(Clone, Debug, Default)]
pub(in crate::lower) struct ClosedCycles(pub(in crate::lower) Option<CycleCapable>);

impl Cx<'_> {
    /// Does the program have the cycle collector: did sema demand it (`Construct::Cycles`: live
    /// code has a class on a cycle of class types)? Without it every class keeps the
    /// release it had before the collector, and a cycle stays allocated.
    pub(in crate::lower) fn collects_cycles(&self) -> bool {
        let index = velt_common::std_hooks::hook_index::cycle_adopt;
        self.demands(index)
    }

    /// Is `ty` a cycle-capable class, or object type, that the collector tracks from its allocation (std's cycles.velt):
    /// not yet one that a weak map's key or value may be or lead to, a lock-set or a freezable one
    /// (their count words carry other marks), nor one of a hierarchy a collection leaves out
    /// ([`Self::collected`]), nor a generator object, whose block holds its function's state and has no
    /// slot word (async_fn/gen_object.rs).
    pub(in crate::lower) fn tracked_class(&mut self, ty: TyId) -> bool {
        self.cycle_class(ty)
            && !self.is_generator_obj(ty)
            && self.collected(ty)
            && !self.lock_counted(ty)
            && !self.freezable(ty)
            && (!self.weak_capable(ty) || self.weak_ref_only(ty))
    }

    /// Does a collection look into dynamic values (did the last pass close them as on a cycle the
    /// collector can walk)?
    pub(in crate::lower) fn traces_any(&self) -> bool {
        self.collects_cycles()
            && crate::lower::record::answer("traces_any", (), |_| {
                (self.boxing.cycles.0.as_ref()).is_some_and(|c| c.any_walked)
            })
    }

    /// May a `new` of `ty` run code of the program before its constructor: a collection that is
    /// due starts there (`FnLower::cycle_safepoint`) and drops what it finds?
    pub(in crate::lower) fn new_may_run_code(&mut self, ty: TyId) -> bool {
        self.tracked_class(ty) && self.collections_run_code()
    }

    /// May what a collection drops run code of the program?
    pub(in crate::lower) fn collections_run_code(&self) -> bool {
        crate::lower::record::answer("collections_run_code", (), |_| {
            (self.boxing.cycles.0.as_ref()).is_some_and(|c| c.runs_code)
        })
    }

    /// Does the class `ty` reach a class of its own hierarchy through the static types of its
    /// fields (an `Element` with `Element[]` children)? Not through `any`, interface values or
    /// closures, whose contents the types don't show (a `Proxy`'s target).
    pub(in crate::lower) fn reaches_itself_typed(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.kind(ty) else {
            return false;
        };
        let root = self.class_root(d);
        let mut seen = FxHashSet::default();
        let mut stack = self.part_types(ty);
        while let Some(t) = stack.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Adt(d2, _) if self.is_class(t) && self.class_root(d2) == root => {
                    return true;
                }
                TyKind::Array(e) | TyKind::Shared(e) => stack.push(e),
                TyKind::Map(k, v) => stack.extend([k, v]),
                _ => stack.extend(self.part_types(t)),
            }
        }
        false
    }

    /// Is `ty` a class whose hierarchy the last pass closed as on a cycle the collector can walk
    /// (cycles_walked.rs), or such an object type? Its release then goes through the cycle collector's
    /// sequence, in a program that has it.
    pub(in crate::lower) fn cycle_class(&self, ty: TyId) -> bool {
        match self.kind(ty) {
            TyKind::Adt(d, _) if self.is_class(ty) => self.cycle_root(self.class_root(d)),
            TyKind::Adt(..) => self.boxed(ty) && self.cycle_object(ty),
            _ => false,
        }
    }

    /// [`Self::cycle_class`] of the object type `ty`.
    pub(in crate::lower) fn cycle_object(&self, ty: TyId) -> bool {
        crate::lower::record::answer("cycle_object", ty, |_| {
            self.collects_cycles()
                && (self.boxing.cycles.0.as_ref()).is_some_and(|c| c.objects.contains(&ty))
        })
    }

    /// Does a captured variable's cell hold an object of the tracked class `ty` on a cycle, and
    /// (`true`) nothing else on one?
    pub(in crate::lower) fn cells_hold(&self, ty: TyId) -> Option<bool> {
        let Some(root) = self.root_of(ty) else {
            // An object type: not told apart.
            return Some(false);
        };
        crate::lower::record::answer("cells_hold", root, |_| {
            let held = &self.boxing.cycles.0.as_ref()?.in_cells;
            (held.any.contains(&root)).then(|| held.only.contains(&root))
        })
    }

    /// [`Self::cycle_class`] of the hierarchy whose root is `root`. Whether the program collects at
    /// all is part of the answer: a function of a class on no cycle is the same in both.
    pub(in crate::lower) fn cycle_root(&self, root: DefId) -> bool {
        crate::lower::record::answer("cycle_class", root, |_| {
            self.collects_cycles()
                && (self.boxing.cycles.0.as_ref()).is_some_and(|c| c.walked.contains(&root))
        })
    }
}

/// The ownership graph, numbered as the walk reaches its nodes.
#[derive(Default)]
pub(super) struct Graph {
    pub(super) nodes: Vec<Node>,
    pub(super) index: FxHashMap<Node, usize>,
    /// The ephemeron edges of the program's weak maps, `K -> V`, from every type a key may be.
    ephemerons: FxHashMap<TyId, Vec<TyId>>,
    /// What the generator objects of each generator class type hold: their functions' states.
    frames: FxHashMap<TyId, Vec<TyId>>,
    /// What the environments of each key capture.
    envs: FxHashMap<Option<CycleKey>, Vec<TyId>>,
    /// The concrete types the tables of each interface type were built for.
    impls: FxHashMap<TyId, Vec<TyId>>,
    /// The interface types whose values were converted to each interface type.
    upcast_from: FxHashMap<TyId, Vec<TyId>>,
    /// The built strict subclasses of each class (`Cx::built_subclasses`).
    subclasses: FxHashMap<DefId, Vec<TyId>>,
    /// Whether a class has an edge to each of its subclasses, not one to `Node::Below`.
    shown: bool,
}

impl Graph {
    fn id(&mut self, n: Node) -> usize {
        if let Some(&i) = self.index.get(&n) {
            return i;
        }
        let i = self.nodes.len();
        self.nodes.push(n.clone());
        self.index.insert(n, i);
        i
    }
}

impl Cx<'_> {
    /// The cycle-capable blocks of the program, as the counted types and this pass's facts
    /// stand (call it once they have settled). With `witness`, also a shortest cycle through
    /// each entry, as the names of the nodes it passes (`entry: a -> b -> a`).
    ///
    /// It reports nothing: a type it substitutes that cannot be reduced (#943, an error only
    /// where a program's code needs that type) counts as `()` here: an edge left out, so at worst a
    /// type on a cycle only through it stays out of the set (a leak, never a wrong free).
    ///
    /// Last, the classes that have to be counted for it (`disposed_parts`, `held_by_cells`).
    pub(in crate::lower) fn cycle_analysis(
        &mut self,
        witness: bool,
    ) -> (CycleCapable, Vec<String>, Vec<TyId>) {
        let mark = self.unreduced.len();
        let (g, comps, edges) = self.cycle_graph(witness);
        let mut witnesses = vec![];
        for comp in comps.iter().filter(|_| witness) {
            let members: std::collections::HashSet<usize> = comp.iter().copied().collect();
            for &i in comp {
                if matches!(g.nodes[i], Node::Ty(t) if !self.counted(t)) {
                    continue;
                }
                let path = cycle_through(i, &members, &edges);
                let names: Vec<String> = (path.iter().chain(path.first()))
                    .map(|&n| self.node_name(&g.nodes[n]))
                    .collect();
                let entry = self.node_name(&g.nodes[i]);
                witnesses.push(format!("{entry}: {}", names.join(" -> ")));
            }
        }
        witnesses.sort();
        witnesses.dedup();
        let mut out = CycleCapable::default();
        let mut alone = vec![];
        let held = self.held_in_cells(&g, &comps, &edges);
        for i in comps.into_iter().flatten() {
            match g.nodes[i].clone() {
                Node::Ty(t) if self.counted(t) => match self.kind(t) {
                    TyKind::Adt(d, _) if self.is_class(t) => {
                        out.roots.insert(self.class_root(d));
                    }
                    _ => {
                        out.tys.insert(t);
                    }
                },
                Node::Ty(t) => alone.push(t),
                Node::Closures(k) => {
                    out.closures.insert(k);
                }
                Node::Iface(t) => {
                    if let TyKind::Dyn(d, _) = self.kind(t) {
                        out.ifaces.insert(d);
                    }
                }
                Node::Dynamics => out.dynamics = true,
                Node::Below(_) => {}
            }
        }
        self.close_walked(&g, &mut out);
        let owned = self.held_by_cells(alone, &held);
        out.in_cells = held.of(&out.walked);
        self.unreduced.truncate(mark);
        let mut count = self.disposed_parts(&g, &out.walked, &edges);
        count.extend(owned);
        (out, witnesses, count)
    }

    /// The ownership graph of the program, its cyclic components (node indices) and its edges
    /// (by node index), as the counted types and this pass's facts stand. `shown`: a cycle of it is
    /// shown to somebody, as the types it passes (its size is then the square of the classes, in a
    /// program where each extends the base class at arguments of its own).
    pub(super) fn cycle_graph(&mut self, shown: bool) -> (Graph, Vec<Vec<usize>>, Vec<Vec<usize>>) {
        let impls = self.iface_impl_types();
        let upcast_from = self.iface_upcasts();
        let subclasses = self.built_subclasses();
        let mut g = Graph {
            ephemerons: self.ephemeron_edges(&impls, &upcast_from, &subclasses),
            frames: self.gen_frame_types(),
            envs: self.env_captures(),
            impls,
            upcast_from,
            subclasses,
            shown,
            ..Graph::default()
        };
        // Every counted block: objects of counted types, and the blocks counted whatever their
        // type, which the other nodes stand for.
        let mut starts: Vec<Node> = (self.table_types().into_iter())
            .filter(|&t| self.counted(t))
            .map(Node::Ty)
            .collect();
        let mut keys: Vec<Option<CycleKey>> = g.envs.keys().cloned().collect();
        keys.sort_by_cached_key(|k| format!("{k:?}"));
        starts.extend(keys.into_iter().map(Node::Closures));
        let mut ifaces: Vec<TyId> = g.impls.keys().copied().collect();
        ifaces.sort_by_key(|t| t.0);
        starts.extend(ifaces.into_iter().map(Node::Iface));
        starts.push(Node::Dynamics);
        let starts: Vec<usize> = starts.into_iter().map(|n| g.id(n)).collect();
        let (comps, edges) = cyclic_components(&starts, &mut |v| {
            let n = g.nodes[v].clone();
            let owned = self.owned(&g, n);
            #[cfg(test)]
            crate::lower::lower_profile::cycle_edges(1, owned.len());
            owned.into_iter().map(|n| g.id(n)).collect()
        });
        (g, comps, edges)
    }

    /// Every type of the table that is a concrete type of this program (not a shape
    /// placeholder, nor a type mentioning one), and none whose fields never end: nothing uses
    /// one, or sema had refused the program (velt_sema `expansive_types.rs`).
    fn table_types(&mut self) -> Vec<TyId> {
        if self.lay.endless.is_none() {
            let hir = self.hir;
            let endless = crate::lower::record::table(|o| unused_endless(hir.program(o)));
            self.lay.endless = Some(endless);
        }
        let endless = self.lay.endless.as_ref().filter(|e| !e.is_empty());
        // A placeholder mentions itself, so this leaves out placeholders too.
        (0..self.types.len() as u32)
            .map(TyId)
            .filter(|&t| !self.mentions_ph(t))
            .filter(|&t| endless.is_none_or(|e| !mentions_one(&self.types, t, e)))
            .collect()
    }

    /// `K -> [V]` for every `WeakMap<K, V>` type of the program: an entry keeps its value
    /// alive while its key lives.
    fn ephemeron_edges(
        &mut self,
        impls: &FxHashMap<TyId, Vec<TyId>>,
        upcast_from: &FxHashMap<TyId, Vec<TyId>>,
        subclasses: &FxHashMap<DefId, Vec<TyId>>,
    ) -> FxHashMap<TyId, Vec<TyId>> {
        let mut out: FxHashMap<TyId, Vec<TyId>> = FxHashMap::default();
        for t in self.table_types() {
            if self.weak_class(t) != Some("WeakMap") {
                continue;
            }
            // The prelude class itself, not a subclass, whose type arguments are its own.
            let TyKind::Adt(d, args) = self.kind(t) else {
                continue;
            };
            if self.class_root(d) != d {
                continue;
            }
            if let [k, v] = args[..] {
                // The entry lives as long as the key object, whatever its dynamic type.
                for kt in self.key_types(k, impls, upcast_from, subclasses) {
                    push_new(out.entry(kt).or_default(), v);
                }
            }
        }
        out
    }

    /// The types a weak map key of static type `k` may be: `k` itself, and the built strict
    /// subclasses of a class, the implementations of an interface (and of the interfaces
    /// converted to it), or the concrete types behind `object` and `any`.
    fn key_types(
        &mut self,
        k: TyId,
        impls: &FxHashMap<TyId, Vec<TyId>>,
        upcast_from: &FxHashMap<TyId, Vec<TyId>>,
        subclasses: &FxHashMap<DefId, Vec<TyId>>,
    ) -> Vec<TyId> {
        let mut out = vec![k];
        match self.kind(k) {
            TyKind::Adt(d, _) if self.is_class(k) && self.has_header(d) => {
                out.extend(subclasses.get(&d).map_or(&[][..], |v| &v[..]));
            }
            TyKind::Dyn(..) if self.is_dynamic(k) => {
                out.extend(sorted(&self.facts.dyn_types));
                out.extend(sorted(&self.facts.object_types));
                let mut all: Vec<TyId> = impls.values().flatten().copied().collect();
                all.sort_by_key(|t| t.0);
                out.extend(all);
            }
            TyKind::Dyn(..) => {
                let mut ifaces = vec![k];
                let mut i = 0;
                while let Some(&cur) = ifaces.get(i) {
                    for &f in upcast_from.get(&cur).map_or(&[][..], |v| &v[..]) {
                        if !ifaces.contains(&f) {
                            ifaces.push(f);
                        }
                    }
                    i += 1;
                }
                for f in ifaces {
                    out.extend(impls.get(&f).map_or(&[][..], |v| &v[..]).iter().copied());
                }
            }
            _ => {}
        }
        out
    }

    /// For each generator class type, the types its objects' states hold: every local of the
    /// generator functions made at that type (a state keeps those live across a `yield`; all
    /// of them is an over-approximation), substituted.
    pub(in crate::lower) fn gen_frame_types(&mut self) -> FxHashMap<TyId, Vec<TyId>> {
        let mut frames: Vec<_> = self.facts.gen_frames.iter().cloned().collect();
        frames.sort_by_cached_key(|f| format!("{f:?}"));
        let mut out: FxHashMap<TyId, Vec<TyId>> = FxHashMap::default();
        for (g, def, targs) in frames {
            let locals: Vec<TyId> = self.fn_def(def).body.locals.iter().map(|l| l.ty).collect();
            for t in locals {
                let t = self.subst(t, &targs);
                push_new(out.entry(g).or_default(), t);
            }
        }
        out
    }

    /// Record that a generator object of class type `g` holds the state of generator `def` at
    /// `targs`.
    pub(in crate::lower) fn note_gen_frame(&mut self, g: TyId, def: DefId, targs: &[TyId]) {
        // Recorded always, read by the cycle analysis (`Boxing::cycles`) and, in a program with
        // weak references, by the trace glue of generator objects (async_fn/gen_trace.rs).
        (self.facts.gen_frames).insert((g, def, targs.to_vec()));
    }

    /// What the environments of each key capture: the types of their captured variables (a
    /// cell holds a value of the variable's type), substituted; a `weak` variable is no edge.
    /// Nor is the function a wrapper captures (`Cx::fn_wrapper`) where both have one key, which is
    /// the usual one once nothing thrown tells them apart (can_throw/): it was there before the
    /// wrapper and is never replaced in it, so the edge alone closes no cycle, and what the function
    /// captures itself is this key's too. A closure without a key may be behind it, though: in a
    /// program that makes one the edge stays.
    fn env_captures(&mut self) -> FxHashMap<Option<CycleKey>, Vec<TyId>> {
        let mut envs: Vec<_> = self.facts.closure_envs.iter().cloned().collect();
        envs.sort_by_cached_key(|e| format!("{e:?}"));
        let keyless = envs.iter().any(|(key, ..)| key.is_none());
        let mut out: FxHashMap<Option<CycleKey>, Vec<TyId>> = FxHashMap::default();
        for (key, def, targs) in envs {
            let f = self.fn_def(def);
            let caps: Vec<TyId> = (f.captures.iter())
                .map(|c| &f.body.locals[c.inner.0 as usize])
                .filter(|l| !l.weak)
                .map(|l| l.ty)
                .collect();
            let mut caps: Vec<TyId> = caps.into_iter().map(|t| self.subst(t, &targs)).collect();
            if !keyless && matches!(self.fn_wrapper(def), Some(Wrapper::Captured)) {
                caps.retain(|&t| self.cycle_key(t) != key);
            }
            let to = out.entry(key).or_default();
            for t in caps {
                push_new(to, t);
            }
        }
        out
    }

    /// The concrete types the tables of each interface type were built for.
    fn iface_impl_types(&mut self) -> FxHashMap<TyId, Vec<TyId>> {
        let mut built: Vec<(DefId, u32, TyId)> = self.facts.iface_impls.iter().copied().collect();
        built.sort_by_key(|&(d, i, t)| (d.0, i, t.0));
        let mut out: FxHashMap<TyId, Vec<TyId>> = FxHashMap::default();
        for (_, index, t) in built {
            let iface = self.impl_iface_ty(index, t);
            push_new(out.entry(iface).or_default(), t);
        }
        out
    }

    /// The interface type implementation `index` gives the concrete type `t`: its interface with
    /// its arguments, bound by matching the implementation's type against `t` or a base of it
    /// (callee.rs `impl_method`).
    pub(in crate::lower) fn impl_iface_ty(&mut self, index: u32, t: TyId) -> TyId {
        let imp = self.hir.imp(index);
        let (iface, iface_args) = (imp.iface, imp.iface_args.clone());
        let Some((_, targs)) = self.implementor(index, t) else {
            ice("an implementation table for a type its implementation does not match");
        };
        let args: Vec<TyId> = iface_args.iter().map(|&a| self.subst(a, &targs)).collect();
        self.intern(TyKind::Dyn(iface, args))
    }

    /// For each class, the class types built with a table (`vtable_types`) that strictly extend it,
    /// by type id: once per analysis, where asking each class node would sort and walk every
    /// built class again (quadratic in the classes of a large program).
    fn built_subclasses(&self) -> FxHashMap<DefId, Vec<TyId>> {
        let mut out: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
        for c in sorted(&self.facts.vtable_types) {
            let TyKind::Adt(mut cd, _) = self.kind(c) else {
                continue;
            };
            if !self.is_class(c) {
                continue;
            }
            // Every class up `c`'s base chain, as `strict_subclass` walks it.
            while let Some(b) = self.adt_def(cd).base {
                let TyKind::Adt(bd, _) = self.kind(b) else {
                    break;
                };
                out.entry(bd).or_default().push(c);
                cd = bd;
            }
        }
        out
    }

    /// For each interface type, the interface types whose values were converted to it
    /// (`Upcast`).
    fn iface_upcasts(&self) -> FxHashMap<TyId, Vec<TyId>> {
        let mut pairs: Vec<(TyId, TyId)> = self.facts.upcasts.iter().copied().collect();
        pairs.sort_by_key(|(a, b)| (a.0, b.0));
        let mut out: FxHashMap<TyId, Vec<TyId>> = FxHashMap::default();
        for (from, to) in pairs {
            if let (TyKind::Dyn(..), TyKind::Dyn(..)) = (self.kind(from), self.kind(to)) {
                push_new(out.entry(to).or_default(), from);
            }
        }
        out
    }

    /// The interface types of the graph that are instantiations of interface `d`.
    fn instances_of(g: &Graph, d: DefId, kind: &mut impl FnMut(TyId) -> TyKind) -> Vec<TyId> {
        let mut out: Vec<TyId> = (g.impls.keys().chain(g.upcast_from.keys()))
            .chain(g.upcast_from.values().flatten())
            .copied()
            .filter(|&t| matches!(kind(t), TyKind::Dyn(x, _) if x == d))
            .collect();
        out.sort_by_key(|t| t.0);
        out.dedup();
        out
    }

    /// The nodes a value of `n` may own a strong reference to.
    fn owned(&mut self, g: &Graph, n: Node) -> Vec<Node> {
        let mut out: Vec<Node> = vec![];
        match n {
            Node::Closures(k) => {
                let tys = g.envs.get(&k).cloned().unwrap_or_default();
                out.extend(tys.into_iter().map(Node::Ty));
                // A function's properties (`f.self = f` through `any`) are `any` values its
                // environment owns (std/lang/hooks/fn_props.velt).
                if self.boxing.fn_props.get() {
                    out.push(Node::Dynamics);
                }
            }
            Node::Iface(d) => {
                let tys = g.impls.get(&d).cloned().unwrap_or_default();
                out.extend(tys.into_iter().map(Node::Ty));
                // The interfaces converted to `d`. Today redundant: an upcast builds `d`'s table
                // for each concrete type behind the converted interface (glue/vtable.rs, the
                // targets of `upcast_impls`), so `impls[d]` already lists those types. Kept so the
                // analysis stays sound if an upcast ever reuses the source's table instead.
                let from = g.upcast_from.get(&d).cloned().unwrap_or_default();
                out.extend(from.into_iter().map(Node::Iface));
            }
            Node::Dynamics => {
                out.extend(sorted(&self.facts.dyn_types).into_iter().map(Node::Ty));
                // Every instantiation of an interface whose values were converted to `any`.
                let mut to_any: Vec<DefId> = self.facts.dyn_to_any.iter().copied().collect();
                to_any.sort_by_key(|d| d.0);
                for d in to_any {
                    let instances = Self::instances_of(g, d, &mut |t| self.kind(t));
                    out.extend(instances.into_iter().map(Node::Iface));
                }
                // A generic closure held as `unknown` (glue/vtable.rs `ClosureAny`).
                out.push(Node::Closures(None));
            }
            Node::Below(d) => {
                let tys = g.subclasses.get(&d).cloned().unwrap_or_default();
                out.extend(tys.into_iter().map(Node::Ty));
            }
            // A class std marks `@acyclic()` (a copy-on-write tree): what its fields hold never
            // leads back to it, so they give it no edges. A weak map entry keyed by one may still
            // (an ephemeron's value is the program's).
            Node::Ty(t) if self.acyclic_class(t) => {
                if let Some(vs) = g.ephemerons.get(&t) {
                    out.extend(vs.iter().copied().map(Node::Ty));
                }
            }
            // What an error keeps of a `cause`, in a program that gives none.
            Node::Ty(t) if matches!(self.kind(t), TyKind::Adt(d, _) if self.no_cause(d)) => {}
            Node::Ty(t) => {
                match self.kind(t) {
                    TyKind::FnPtr { .. } => {
                        out.push(Node::Closures(self.cycle_key(t)));
                        out.push(Node::Closures(None));
                    }
                    TyKind::Closure(_) => out.push(Node::Closures(None)),
                    TyKind::Dyn(d, _) if self.is_generic_fn_value(t) => {
                        out.push(Node::Closures(Some(CycleKey::Generic(d))));
                        out.push(Node::Closures(None));
                        out.push(Node::Iface(t));
                    }
                    TyKind::Dyn(..) if self.is_dynamic(t) => out.push(Node::Dynamics),
                    TyKind::Dyn(..) => out.push(Node::Iface(t)),
                    _ => {}
                }
                let mut owned = self.owned_tys(t);
                // What a field of an object built in order holds of such a family was made before
                // it, so no ring closes through it (module_state/atomic_class.rs "Chains").
                if self.is_class(t) && self.ordered_class(t) {
                    let before: Vec<bool> = owned.iter().map(|&f| self.made_before(f)).collect();
                    let mut before = before.into_iter();
                    owned.retain(|_| !before.next().unwrap_or(false));
                }
                out.extend(owned.into_iter().map(Node::Ty));
                // It may be an object of any subclass that was built, which owns what the
                // subclass's fields hold. Only strict subclasses: "is a" is not "owns", and
                // an edge to the class itself or to a base would close a cycle no object
                // graph has.
                if let TyKind::Adt(d, _) = self.kind(t) {
                    if self.is_class(t) && self.has_header(d) {
                        match (g.subclasses.get(&d), g.shown) {
                            (None, _) => {}
                            (Some(below), true) => out.extend(below.iter().copied().map(Node::Ty)),
                            (Some(_), false) => out.push(Node::Below(d)),
                        }
                    }
                }
                if let Some(vs) = g.ephemerons.get(&t) {
                    out.extend(vs.iter().copied().map(Node::Ty));
                }
                // A generator object holds its function's state after the class's fields.
                if let Some(fs) = g.frames.get(&t) {
                    out.extend(fs.iter().copied().map(Node::Ty));
                }
            }
        }
        out
    }

    /// Is a value of type `t` an object of a family built in order, or that or nothing?
    fn made_before(&mut self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Option(x, _) => self.is_class(x) && self.ordered_class(x),
            _ => self.is_class(t) && self.ordered_class(t),
        }
    }

    /// The types a value of `t` owns directly, by its static type.
    fn owned_tys(&mut self, t: TyId) -> Vec<TyId> {
        match self.kind(t) {
            // A `shared<T>` is a copy with an atomic count of its own.
            TyKind::Shared(_) => vec![],
            TyKind::Array(e) | TyKind::Option(e, _) => vec![e],
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => vec![a, b],
            TyKind::Tuple(es) => es,
            TyKind::Adt(d, args) => {
                // A class's weak fields are no edges (weak_fields.rs).
                let mut tys = match self.is_class(t) {
                    true => self.adt_edge_tys(t),
                    false => self.part_types(t),
                };
                // What a type keeps behind the runtime's pointers: an argument for a parameter no
                // field shows (a `Mutex<T>`, a runtime handle's element). A parameter a field
                // shows has its edges in that field's type, which leaves out what is no edge
                // there (`shared<T>`, a `weak` field). A weak collection's entries are the
                // runtime's (the ephemeron edges stand for them), while its fields and a
                // subclass's are its own.
                if self.weak_class(t).is_none() {
                    let fields: Vec<TyId> = match self.hir.def(d) {
                        velt_sema::hir::Def::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                        velt_sema::hir::Def::Enum(e) => {
                            e.variants.iter().flat_map(|v| v.payload.clone()).collect()
                        }
                        _ => vec![],
                    };
                    for (i, a) in args.into_iter().enumerate() {
                        if !fields.iter().any(|&f| self.mentions_param(f, i as u32)) {
                            tys.push(a);
                        }
                    }
                }
                tys
            }
            _ => vec![],
        }
    }
}

impl Cx<'_> {
    /// Does `t`, a type as a definition writes it, mention its type parameter `i`?
    pub(in crate::lower) fn mentions_param(&self, t: TyId, i: u32) -> bool {
        match self.raw_kind(t) {
            TyKind::Param(n) => *n == i,
            TyKind::Adt(_, ts) | TyKind::Dyn(_, ts) | TyKind::Tuple(ts) | TyKind::Op(_, ts) => {
                ts.iter().any(|&x| self.mentions_param(x, i))
            }
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => {
                self.mentions_param(*e, i)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                self.mentions_param(*a, i) || self.mentions_param(*b, i)
            }
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => {
                params.iter().any(|&x| self.mentions_param(x, i))
                    || self.mentions_param(*ret, i)
                    || self.mentions_param(*throws, i)
            }
            _ => false,
        }
    }

    /// Does the class `sub` extend `sup`, directly or not (and is not `sup` itself)?
    pub(in crate::lower) fn strict_subclass(&self, mut sub: DefId, sup: DefId) -> bool {
        while let Some(b) = self.adt_def(sub).base {
            let TyKind::Adt(bd, _) = self.kind(b) else {
                return false;
            };
            if bd == sup {
                return true;
            }
            sub = bd;
        }
        false
    }
}

fn sorted(s: &FxHashSet<TyId>) -> Vec<TyId> {
    let mut v: Vec<TyId> = s.iter().copied().collect();
    v.sort_by_key(|t| t.0);
    v
}

fn push_new<T: PartialEq>(v: &mut Vec<T>, t: T) {
    if !v.contains(&t) {
        v.push(t);
    }
}
