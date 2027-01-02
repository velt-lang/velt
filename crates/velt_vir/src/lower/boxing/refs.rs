//! The walk over what a value refers to: the counted types reached from a type through fields,
//! elements, payloads, function environments and dynamic values stored inline, up to the next
//! counted object, as the trace glue visits them (glue/trace.rs).
//!
//! Trace glue asks one question of it, whether a value refers to anything ([`Cx::refers`]): for
//! every part of every type it traces, and in each place that traces a dynamic value for every
//! function type one may hold. The counted types are fixed during a pass, so each type is
//! answered once per pass ([`RefsMemo`]): the walk from a type answers every type it meets, and
//! a later walk stops at them. (Walking each time took most of the lowering of a program whose
//! `any` values hold hundreds of function types.)

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{DefId, TyId, TyKind};

use super::Boxing;
use crate::lower::{record, Cx};

/// What the walk visits: a type, or what a dynamic value may hold (`Boxing::dyn_types`), which
/// every dynamic type shares.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(in crate::lower) enum Node {
    Ty(TyId),
    Held,
    /// A value of this uncounted type in the box of a dynamic value (`Cx::value_box`).
    Boxed(TyId),
    /// An object of any built class that extends this one: stored inline, or (`true`) counted.
    /// One node for every instantiation of the class, whose subclasses are the same: a program
    /// where each of its classes extends the base at arguments of its own would otherwise walk
    /// all of them for each.
    Below(DefId, bool),
}

/// A node leads to another directly.
#[derive(Clone, Copy, Debug)]
pub(in crate::lower) struct Link {
    pub(in crate::lower) from: Node,
    pub(in crate::lower) to: Node,
    /// The reference may be written once others see what holds it. Any other (a field only
    /// constructors write, a value a closure captures) is to an object that was there before its
    /// holder was known, so a cycle has at least one later reference.
    pub(in crate::lower) later: bool,
}

/// Closures, each at its type arguments.
type Closures = std::rc::Rc<[(DefId, Vec<TyId>)]>;

/// The answers of one pass (`None` counted types: this pass's).
#[derive(Default)]
pub(in crate::lower) struct RefsMemo {
    /// Does a value of the type refer to a counted object?
    refers: FxHashMap<Node, bool>,
    /// The function types a dynamic value may hold in a box of its own whose environment the
    /// trace glue visits (weak_object.rs `trace_dyn_fn`), sorted.
    pub(in crate::lower) held_fns: Option<std::rc::Rc<[TyId]>>,
    /// The closures of each function type whose environment refers to a counted object
    /// (glue/trace_env.rs).
    pub(in crate::lower) closures: FxHashMap<TyId, Closures>,
}

impl RefsMemo {
    /// Takes the closures that are `gone` out of the answers about the version before: the glue that
    /// looked into one is lowered again once the closures of this version are known (kept.rs
    /// `trace_again`).
    pub(in crate::lower) fn forget(&mut self, gone: impl Fn(DefId) -> bool) {
        for closures in self.closures.values_mut() {
            if closures.iter().any(|(d, _)| gone(*d)) {
                *closures = (closures.iter().filter(|(d, _)| !gone(*d)))
                    .cloned()
                    .collect();
            }
        }
    }

    /// Does an answer both have differ (a splice, kept_answers.rs)?
    pub(in crate::lower) fn differs(&self, now: &RefsMemo) -> bool {
        let fns = self.held_fns.as_ref().zip(now.held_fns.as_ref());
        (self.refers.iter()).any(|(n, r)| now.refers.get(n).is_some_and(|x| x != r))
            || (self.closures.iter()).any(|(t, c)| now.closures.get(t).is_some_and(|x| x != c))
            || fns.is_some_and(|(was, now)| was != now)
    }
}

/// One walk, or several that share what they saw.
#[derive(Default)]
pub(in crate::lower) struct RefsWalk {
    /// The counted types met, in the order met.
    pub(in crate::lower) found: Vec<TyId>,
    listed: FxHashSet<TyId>,
    seen: FxHashSet<Node>,
    /// The node whose parts are being visited.
    at: Option<Node>,
    /// For the memo: the nodes that refer to a counted type themselves, and which node each one
    /// was reached from.
    memo: Option<Reached>,
    /// For the cycle analysis ([`Cx::ref_links`]): each node and one it leads to directly.
    links: Option<Vec<Link>>,
    /// The part being walked may be written once others see what holds it ([`Link::later`]).
    later: bool,
    /// Those links are for the collector's table ([`Cx::ways_to_tracked`]): what the glue of this pass
    /// visits, not what it would once the analysis says so.
    as_built: bool,
    /// The types of the captured variables whose cells the walk came to, where it lists them
    /// (`Boxing::weak_cells`).
    pub(in crate::lower) cells: Option<Vec<TyId>>,
}

#[derive(Default)]
struct Reached {
    refer: Vec<Node>,
    from: FxHashMap<Node, Vec<Node>>,
}

impl RefsWalk {
    /// A walk that lists the captured variables whose cells it comes to (`cells`).
    pub(in crate::lower) fn listing_cells() -> Self {
        RefsWalk {
            cells: Some(vec![]),
            ..Default::default()
        }
    }

    fn found(&mut self, t: TyId) {
        if self.listed.insert(t) {
            self.found.push(t);
        }
        if let (Some(m), Some(at)) = (&mut self.memo, self.at) {
            m.refer.push(at);
        }
        self.link(Node::Ty(t));
    }

    /// The node being visited leads to `n`.
    fn link(&mut self, n: Node) {
        if let (Some(links), Some(at)) = (&mut self.links, self.at) {
            links.push(Link {
                from: at,
                to: n,
                later: self.later,
            });
            #[cfg(test)]
            crate::lower::lower_profile::cycle_edges(0, 1);
        }
    }

    /// The answers of a finished walk for the memo: a node refers to a counted type when one
    /// that does is reached from it.
    fn answers(self) -> impl Iterator<Item = (Node, bool)> {
        let Reached { refer, from } = self.memo.unwrap_or_default();
        let (mut yes, mut work) = (FxHashSet::default(), refer);
        while let Some(n) = work.pop() {
            if yes.insert(n) {
                work.extend(from.get(&n).into_iter().flatten());
            }
        }
        (self.seen.into_iter()).map(move |n| (n, yes.contains(&n)))
    }
}

impl Cx<'_> {
    /// Does a value of `t` stored inline refer to counted objects the trace glue visits (one
    /// that is counted is one)?
    pub(in crate::lower) fn refers(&mut self, t: TyId) -> bool {
        self.asks_early(crate::lower::late_answers::traces::Early::Refers(t));
        crate::lower::record::answer("refers", t, |_| self.find_refers(t))
    }

    fn find_refers(&mut self, t: TyId) -> bool {
        if self.counted(t) {
            return true;
        }
        if let Some(&r) = self.refs.refers.get(&Node::Ty(t)) {
            return r;
        }
        let mut w = RefsWalk {
            memo: Some(Reached::default()),
            ..Default::default()
        };
        self.walk_refs(None, t, &mut w);
        self.refs.refers.extend(w.answers());
        self.refs.refers.get(&Node::Ty(t)).is_some_and(|&r| r)
    }

    /// Visit node `n`, reached from the walk's current one: false when it was visited, by this
    /// walk or by an earlier one whose answer the memo has.
    fn enter_ref(&mut self, w: &mut RefsWalk, n: Node) -> bool {
        w.link(n);
        if let (Some(m), Some(at)) = (&mut w.memo, w.at) {
            match self.refs.refers.get(&n) {
                Some(true) => m.refer.push(at),
                Some(false) => {}
                None => m.from.entry(n).or_default().push(at),
            }
        }
        if w.memo.is_some() && self.refs.refers.contains_key(&n) {
            return false;
        }
        let new = w.seen.insert(n);
        #[cfg(test)]
        if new {
            if let Node::Ty(t) = n {
                crate::lower::lower_profile::walk_answered(
                    match (&w.memo, &w.links) {
                        (Some(_), _) => "refers",
                        (None, _) if w.as_built => "refs of the collector's table",
                        (None, None) => "refs of the closing pass",
                        (None, Some(_)) => "refs of the cycle analysis",
                    },
                    t,
                );
            }
        }
        new
    }

    /// Add the counted types an inline value of `t` refers to directly to `w` (`b`: the counted
    /// types; `None`: this pass's).
    pub(in crate::lower) fn walk_refs(&mut self, b: Option<&Boxing>, t: TyId, w: &mut RefsWalk) {
        let counted = match b {
            Some(b) => self.counted_in(b, t),
            None => self.counted(t),
        };
        if counted {
            w.found(t);
            // A typed proxy (#823) is its `Proxy` object, which the trace glue visits instead.
            let proxy = b.unwrap_or(&self.boxing).proxy_class.get();
            if let Some(d) = proxy.filter(|_| self.proxiable_in(b.unwrap_or(&self.boxing), t)) {
                let pty = self.intern(TyKind::Adt(d, vec![]));
                w.found(pty);
            }
            return;
        }
        if !self.enter_ref(w, Node::Ty(t)) {
            return;
        }
        let from = w.at.replace(Node::Ty(t));
        let later = std::mem::replace(&mut w.later, false);
        self.walk_ref_parts(b, t, w);
        w.later = later;
        w.at = from;
    }

    fn walk_ref_parts(&mut self, b: Option<&Boxing>, t: TyId, w: &mut RefsWalk) {
        match self.kind(t) {
            TyKind::Option(e, _) => self.walk_refs(b, e, w),
            TyKind::Array(e) => {
                w.later = true;
                self.walk_refs(b, e, w);
            }
            // A function value: what the environments of the closures made at its key own
            // (glue/trace_env.rs). An environment is counted, so what it owns are the children
            // of a child; listing them here is what the weak-capable walk needs, and the trace
            // glue visits a function value exactly when this finds something.
            _ if self.holds_env(t) => {
                let closures = self.traced_closures(b, t);
                for (def, targs) in closures {
                    // One that changes a variable is visited whatever it owns (`env_refers`).
                    let watched = self.hir.closure_changes().get(&def).is_some();
                    if let (true, Some(m), Some(at)) = (watched, &mut w.memo, w.at) {
                        m.refer.push(at);
                    }
                    for (ct, cell) in self.env_owned(def, &targs) {
                        // A tracked cell is visited itself.
                        if cell && b.is_none() && self.cycle_cell(ct) {
                            if let (Some(m), Some(at)) = (&mut w.memo, w.at) {
                                m.refer.push(at);
                            }
                        }
                        if let (true, Some(cells)) = (cell, &mut w.cells) {
                            cells.push(ct);
                        }
                        w.later = cell;
                        self.walk_refs(b, ct, w);
                    }
                }
            }
            // A dynamic value may hold any counted type a dynamic value holds (issue #926);
            // the trace glue asks its descriptor (weak_object.rs). So may an interface value
            // whose tables keep `any` tables.
            TyKind::Dyn(d, _)
                if self.is_dynamic(t)
                    || (b.unwrap_or(&self.boxing).weak_object.get()
                        && b.unwrap_or(&self.boxing).dyn_to_any.contains(&d)) =>
            {
                let weak = b.unwrap_or(&self.boxing).weak_object.get();
                // The cycle analysis asks before the glue looks into them (`Cx::traces_any`).
                let cycles = match w.links {
                    Some(_) if !w.as_built => self.collects_cycles(),
                    _ => b.is_none() && self.traces_any(),
                };
                if cycles && !weak {
                    // What the program puts into one is known once the pass is over.
                    if let (Some(m), Some(at)) = (&mut w.memo, w.at) {
                        m.refer.push(at);
                        return;
                    }
                }
                if (weak || cycles) && self.enter_ref(w, Node::Held) {
                    let from = w.at.replace(Node::Held);
                    w.later = false;
                    self.walk_held(b, w);
                    w.at = from;
                }
            }
            // An interface value: the object its data points to, one of those its implementation
            // tables were built for, or what the value in its own box refers to (glue/trace_dyn.rs).
            TyKind::Dyn(i, _) if !self.is_dynamic(t) => {
                for (_, c) in self.iface_counted(b, i) {
                    w.found(c);
                }
                for (_, c) in self.iface_boxed(b, i) {
                    self.walk_refs(b, c, w);
                }
            }
            // An uncounted object: its owner holds the only reference, so what its fields
            // refer to is the owner's (glue/trace.rs `trace_value`). One with a vtable may be any
            // built class of its hierarchy, whose table has its trace glue.
            TyKind::Adt(..) if self.is_class(t) => {
                for c in self.classes_to_walk(b, t, false, w) {
                    let from = self.at_class(t, c, false, w);
                    let parts = self.adt_edge_tys(c);
                    self.walk_parts(b, c, parts, w);
                    w.at = from;
                }
            }
            TyKind::Adt(..) | TyKind::Tuple(_) | TyKind::Result(..) => {
                let parts = self.part_types(t);
                self.walk_parts(b, t, parts, w);
            }
            _ => {}
        }
    }

    /// The types that reach `object` in a program with weak ones (`Boxing::dyn_types`).
    pub(in crate::lower) fn held_types(&self, b: Option<&Boxing>) -> Vec<TyId> {
        crate::lower::record::answer("held_types", (), |o| {
            let all = &b.unwrap_or(&self.boxing).dyn_types;
            let mut tys: Vec<TyId> = all.all(o).copied().collect();
            tys.sort_by_key(|t| t.0);
            tys
        })
    }

    /// The `parts` of a value of type `t`, each told whether it may be written later: the fields
    /// first, in order (none is left out before the last field's), then what is no field.
    fn walk_parts(&mut self, b: Option<&Boxing>, t: TyId, parts: Vec<TyId>, w: &mut RefsWalk) {
        let fields = match w.links {
            Some(_) => self.edge_fields(t),
            None => vec![],
        };
        let older = self.holds_older(t);
        for (i, p) in parts.into_iter().enumerate() {
            w.later = match fields.get(i) {
                _ if older => false,
                Some(&f) => {
                    self.note_read_by_all(crate::lower::kept::About::Written(t, f, false));
                    self.field_given_late(t, f)
                }
                None => true,
            };
            self.walk_refs(b, p, w);
        }
        w.later = false;
    }

    /// The types a dynamic value may hold.
    fn walk_held(&mut self, b: Option<&Boxing>, w: &mut RefsWalk) {
        let tys = match b.unwrap_or(&self.boxing).weak_object.get() {
            true => self.held_types(b),
            false => {
                let mut tys: Vec<TyId> = self.facts.dyn_held.iter().copied().collect();
                tys.sort_by_key(|t| t.0);
                tys
            }
        };
        for d in tys {
            let counted = match b {
                Some(b) => self.counted_in(b, d),
                None => self.counted(d),
            };
            if counted {
                w.found(d);
            } else if self.holds_env(d) {
                // A function value in its box: what its environment owns (weak_object.rs
                // `trace_dyn`).
                self.walk_refs(b, d, w);
            } else if self.value_box(d) && self.enter_ref(w, Node::Boxed(d)) {
                // An object literal in its box: what it holds, but for the keys its type lacks, which
                // one that nothing writes to has from the start.
                let from = w.at.replace(Node::Boxed(d));
                let extras = self.extras_part(d);
                for p in self.part_types(d) {
                    if Some(p) != extras {
                        self.walk_refs(b, p, w);
                    }
                }
                w.at = from;
            }
        }
    }

    /// The inline values an object of exactly the counted type `t` holds.
    fn object_parts(&mut self, b: Option<&Boxing>, t: TyId) -> Vec<TyId> {
        let mut parts = match self.kind(t) {
            TyKind::Adt(..) if self.is_class(t) => self.adt_edge_tys(t),
            TyKind::Array(e) => vec![e],
            _ => self.part_types(t),
        };
        // A generator object also holds its function's state (async_fn/gen_trace.rs).
        if self.is_generator_obj(t) {
            let bx = b.unwrap_or(&self.boxing);
            parts.extend(bx.gen_types.of(&t).cloned().unwrap_or_default());
        }
        parts
    }

    /// The classes an object of the counted type `t` may be, for its trace glue: `t` alone, or
    /// with a vtable every built class of its hierarchy.
    fn object_classes(&mut self, b: Option<&Boxing>, t: TyId) -> Vec<TyId> {
        match self.traceable(t) {
            true => vec![t],
            false => self.hierarchy_classes(b, t),
        }
    }

    /// Add the counted types an object of the counted type `t` refers to directly (what its
    /// trace glue visits) to `w`.
    pub(in crate::lower) fn walk_object_refs(
        &mut self,
        b: Option<&Boxing>,
        t: TyId,
        w: &mut RefsWalk,
    ) {
        for c in self.classes_to_walk(b, t, true, w) {
            let from = self.at_class(t, c, true, w);
            let parts = self.object_parts(b, c);
            self.walk_parts(b, c, parts, w);
            w.later = !self.holds_older(c);
            for p in self.proxy_traced_as(b, c) {
                w.found(p);
            }
            w.later = false;
            w.at = from;
        }
    }

    /// The classes an object of `t` may be ([`Self::object_classes`]) that `w` still has to walk
    /// for it: `t`, and with the first instantiation of its class that is met those below it
    /// (`Node::Below`, `counted`: which one), in their one order.
    fn classes_to_walk(
        &mut self,
        b: Option<&Boxing>,
        t: TyId,
        counted: bool,
        w: &mut RefsWalk,
    ) -> Vec<TyId> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return vec![t];
        };
        if self.traceable(t) {
            return vec![t];
        }
        if self.has_subclasses(d) && self.enter_ref(w, Node::Below(d, counted)) {
            return self.hierarchy_classes(b, t);
        }
        match self.class_built(b, t) {
            true => vec![t],
            false => vec![],
        }
    }

    /// Does the program build the tables of class `t`?
    pub(in crate::lower) fn class_built(&self, b: Option<&Boxing>, t: TyId) -> bool {
        if b.is_none() {
            self.asks_early(crate::lower::late_answers::traces::Early::Built(t));
        }
        record::answer("class_built", t, |o| {
            // By type number (`close_weak`).
            let built = b.unwrap_or(&self.boxing).built_classes.whole(o);
            built.binary_search_by_key(&t.0, |c| c.0).is_ok()
        })
    }

    /// `w` goes on to the parts of `c`, one of [`Self::classes_to_walk`] of `t`: they are what
    /// `t` leads to, or what the classes below it do. The node it was at.
    fn at_class(&mut self, t: TyId, c: TyId, counted: bool, w: &mut RefsWalk) -> Option<Node> {
        match self.kind(t) {
            TyKind::Adt(d, _) if c != t && w.at.is_some() => w.at.replace(Node::Below(d, counted)),
            _ => w.at,
        }
    }

    /// What the objects of the counted types `roots` lead to, and what those lead to in turn: a
    /// link per reference, from a type to a counted type or to a type stored inline, whose own
    /// links follow, so that each type is walked once however many objects hold it. `enters`:
    /// the counted types whose objects are walked. `as_built`: `RefsWalk::as_built`. And from the values of
    /// the types `variables`, that captured variables' cells hold.
    pub(super) fn ref_links(
        &mut self,
        (roots, variables): (Vec<TyId>, &[TyId]),
        enters: impl Fn(&mut Self, TyId) -> bool,
        as_built: bool,
    ) -> Vec<Link> {
        debug_assert!(
            record::table(|o| self
                .boxing
                .built_classes
                .whole(o)
                .is_sorted_by(|a, b| a.0 < b.0)),
            "ICE: the built classes are not in order (`classes_to_walk`)"
        );
        let mut w = RefsWalk {
            links: Some(vec![]),
            as_built,
            ..Default::default()
        };
        let mut seen: FxHashSet<TyId> = roots.iter().copied().collect();
        let (mut work, mut taken) = (roots, 0);
        for &v in variables {
            w.at = None;
            self.walk_refs(None, v, &mut w);
        }
        work.extend(w.found.iter().copied().filter(|&c| seen.insert(c)));
        taken += w.found.len();
        while let Some(t) = work.pop() {
            if !enters(self, t) {
                continue;
            }
            w.at = Some(Node::Ty(t));
            if !as_built && self.is_array_method(t) {
                // Its bound arguments are an array of its own: what they hold is all it leads to.
                let any = self.any_ty();
                self.walk_refs(None, any, &mut w);
            } else {
                self.walk_object_refs(None, t, &mut w);
            }
            work.extend((w.found[taken..].iter().copied()).filter(|&c| seen.insert(c)));
            taken = w.found.len();
        }
        w.links.unwrap_or_default()
    }

    /// The blocks a collection looks through, by type: the counted types of no class, whose objects
    /// have descriptors, nor lock-set, whose objects another task may reach, that the trace glue of
    /// the tracked classes `of`, and the tracked `cells` of variables, lead to and that lead to one again. And everything the walk met
    /// that leads to a tracked class. Asked of the types, not noted as the glue is lowered: a function
    /// kept from an earlier pass isn't. Each type is walked once, however many refer to it, then the
    /// links are followed back.
    pub(in crate::lower) fn ways_to_tracked(
        &mut self,
        of: Vec<TyId>,
        cells: &[TyId],
    ) -> (Vec<TyId>, FxHashSet<Node>) {
        let mut holders: FxHashMap<Node, Vec<Node>> = FxHashMap::default();
        for Link { from, to, .. } in self.ref_links((of, cells), |_, _| true, true) {
            holders.entry(to).or_default().push(from);
        }
        let mut met: Vec<TyId> = (holders.keys())
            .filter_map(|n| match n {
                Node::Ty(t) => Some(*t),
                Node::Held | Node::Boxed(_) | Node::Below(..) => None,
            })
            .collect();
        met.sort_by_key(|t| t.0);
        met.retain(|&t| self.counted(t));
        let mut back: Vec<Node> = vec![];
        for &t in &met {
            if self.tracked_class(t) {
                back.push(Node::Ty(t));
            }
        }
        // A variable of such a type is held in a tracked cell, or as one is.
        back.extend(cells.iter().map(|&t| Node::Ty(t)));
        let mut leads = FxHashSet::default();
        while let Some(n) = back.pop() {
            if leads.insert(n) {
                back.extend(holders.remove(&n).unwrap_or_default());
            }
        }
        met.retain(|&t| {
            leads.contains(&Node::Ty(t))
                && !self.is_class(t)
                && !self.tracked_class(t)
                && !self.lock_counted(t)
        });
        (met, leads)
    }

    /// Is what an object of the counted type `t` refers to set as it is made, and so older than it? A
    /// proxy's target, and the `this` and the arguments an array's method was bound to. Such
    /// objects alone close no cycle.
    pub(super) fn holds_older(&self, t: TyId) -> bool {
        self.is_proxy_class(t) || self.is_array_method(t)
    }

    fn is_proxy_class(&self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Adt(d, _) if Some(d) == self.boxing.proxy_class.get())
    }

    /// Does an object of the counted type `t` refer to counted objects (is its trace glue more
    /// than nothing)?
    pub(in crate::lower) fn object_refers(&mut self, t: TyId) -> bool {
        let mut refers = false;
        for c in self.object_classes(None, t) {
            refers |= self.exact_refers(c);
        }
        refers
    }

    /// [`Self::object_refers`] of an object of exactly the type `t`: what its own trace glue
    /// visits (`Glue::ObjTrace` for a class with a vtable).
    pub(in crate::lower) fn exact_refers(&mut self, t: TyId) -> bool {
        let parts = self.object_parts(None, t);
        // Every part is asked, also after one that refers: a question interns types, whose order
        // the lowered program follows.
        let mut refers = false;
        for p in parts {
            refers |= self.refers(p);
        }
        !self.proxy_traced_as(None, t).is_empty() || refers
    }
}
