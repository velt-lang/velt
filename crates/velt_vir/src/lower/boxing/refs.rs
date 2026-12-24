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
use crate::lower::Cx;

/// What the walk visits: a type, or what a dynamic value may hold (`Boxing::dyn_types`), which
/// every dynamic type shares.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Node {
    Ty(TyId),
    Held,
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
    links: Option<Vec<(Node, Node)>>,
}

#[derive(Default)]
struct Reached {
    refer: Vec<Node>,
    from: FxHashMap<Node, Vec<Node>>,
}

impl RefsWalk {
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
            links.push((at, n));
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
        crate::lower::record::answer("refers", t, || self.find_refers(t))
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
            self.extra_source_refs(b, t, w);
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
        self.walk_ref_parts(b, t, w);
        w.at = from;
    }

    fn walk_ref_parts(&mut self, b: Option<&Boxing>, t: TyId, w: &mut RefsWalk) {
        match self.kind(t) {
            TyKind::Option(e, _) | TyKind::Array(e) => self.walk_refs(b, e, w),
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
                    Some(_) => self.collects_cycles(),
                    None => b.is_none() && self.traces_any(),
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
                    self.walk_held(b, w);
                    w.at = from;
                }
            }
            // A function value: what the environments of the closures made at its key own
            // (glue/trace_env.rs). An environment is counted, so what it owns are the children
            // of a child; listing them here is what the weak-capable walk needs, and the trace
            // glue visits a function value exactly when this finds something.
            TyKind::FnPtr { .. } => {
                let closures = self.traced_closures(b, t);
                for (def, targs) in closures {
                    for (ct, _) in self.env_owned(def, &targs) {
                        self.walk_refs(b, ct, w);
                    }
                }
            }
            // An interface value: the object its data points to, one of the class instances its
            // implementation tables were built for (glue/trace_dyn.rs).
            TyKind::Dyn(i, _) if !self.is_dynamic(t) => {
                for (_, c) in self.iface_counted(b, i) {
                    w.found(c);
                }
            }
            // An uncounted object: its owner holds the only reference, so what its fields
            // refer to is the owner's (glue/trace.rs `trace_value`). One with a vtable may be any
            // built class of its hierarchy, whose table has its trace glue.
            TyKind::Adt(..) if self.is_class(t) => {
                let classes = match self.traceable(t) {
                    true => vec![t],
                    false => self.hierarchy_classes(b, t),
                };
                for c in classes {
                    for f in self.adt_edge_tys(c) {
                        self.walk_refs(b, f, w);
                    }
                }
                self.extra_source_refs(b, t, w);
            }
            TyKind::Adt(..) | TyKind::Tuple(_) | TyKind::Result(..) => {
                for p in self.part_types(t) {
                    self.walk_refs(b, p, w);
                }
            }
            _ => {}
        }
    }

    /// For std's `ExtraKeys` as `t`: the counted types of the objects the pointer to one may lead
    /// to instead (extra_tags.rs), which the trace glue visits as such.
    fn extra_source_refs(&mut self, b: Option<&Boxing>, t: TyId, w: &mut RefsWalk) {
        if !self.is_extra_keys(t) {
            return;
        }
        for (_, s) in self.extra_tags() {
            let counted = match b {
                Some(b) => self.counted_in(b, s),
                None => self.counted(s),
            };
            if counted {
                w.found(s);
            }
        }
    }

    /// The types a dynamic value may hold.
    fn walk_held(&mut self, b: Option<&Boxing>, w: &mut RefsWalk) {
        let bx = b.unwrap_or(&self.boxing);
        let mut tys: Vec<TyId> = match bx.weak_object.get() {
            true => bx.dyn_types.all().copied().collect(),
            false => self.facts.dyn_types.iter().copied().collect(),
        };
        tys.sort_by_key(|t| t.0);
        for d in tys {
            let counted = match b {
                Some(b) => self.counted_in(b, d),
                None => self.counted(d),
            };
            if counted {
                w.found(d);
            } else if matches!(self.kind(d), TyKind::FnPtr { .. }) {
                // A function value in its box, which the `any` owns alone: what its environment
                // owns (weak_object.rs `trace_dyn`).
                self.walk_refs(b, d, w);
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
        for c in self.object_classes(b, t) {
            for p in self.object_parts(b, c) {
                self.walk_refs(b, p, w);
            }
            for p in self.proxy_traced_as(b, c) {
                w.found(p);
            }
        }
    }

    /// What the objects of the counted types `roots` lead to, and what those lead to in turn: a
    /// link per reference, from a type to a counted type or to a type stored inline, whose own
    /// links follow, so that each type is walked once however many objects hold it. `enters`:
    /// the counted types whose objects are walked.
    pub(super) fn ref_links(
        &mut self,
        roots: Vec<TyId>,
        enters: impl Fn(&mut Self, TyId) -> bool,
    ) -> Vec<(Node, Node)> {
        let mut w = RefsWalk {
            links: Some(vec![]),
            ..Default::default()
        };
        let mut seen: FxHashSet<TyId> = roots.iter().copied().collect();
        let (mut work, mut taken) = (roots, 0);
        while let Some(t) = work.pop() {
            if !enters(self, t) {
                continue;
            }
            if self.is_proxy_class(t) {
                // A proxy's target is set as it is made, so it is an older object: proxies of
                // proxies alone close no cycle. A walk of its own, so its links are its objects'.
                let mut own = RefsWalk::default();
                self.walk_object_refs(None, t, &mut own);
                w.at = Some(Node::Ty(t));
                for c in own.found.into_iter().filter(|&c| c != t) {
                    w.found(c);
                }
            } else {
                w.at = Some(Node::Ty(t));
                self.walk_object_refs(None, t, &mut w);
            }
            work.extend((w.found[taken..].iter().copied()).filter(|&c| seen.insert(c)));
            taken = w.found.len();
        }
        w.links.unwrap_or_default()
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
