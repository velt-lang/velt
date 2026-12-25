//! The fields of a dynamic type that crossing objects hold (#4688): what the program stores in them
//! (`super::graph`'s `fields`) crosses with the objects.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

use super::containers::{followed, Containers};
use super::from_std::given_by_std;
use super::graph::{
    field_key, untraced_field, untraced_value, FieldKey, Graph, Node, Why, CROSSES,
};
use super::{types, Propagation};

impl Propagation {
    /// What the program stores in the dynamic fields `fields` crosses; whether a flag changed.
    fn cross_named(&mut self, cx: &Ctx, g: &Graph, fields: Vec<(String, Why)>) -> bool {
        let mut changed = false;
        self.cross_filled(g, &fields);
        let keyed = (fields.into_iter()).map(|(name, w)| {
            let key = w.field.and_then(|(d, i)| field_key(cx, d, i));
            (key.unwrap_or(FieldKey::Name(name)), w)
        });
        for (key, w) in by_name(cx, keyed) {
            for n in g.field_nodes(&key) {
                changed |= self.cross_stored(cx, g, n, w);
            }
        }
        changed
    }

    /// What the program stores in the dynamic fields of crossing objects crosses with them; whether
    /// a flag changed.
    pub(super) fn cross_fields(
        &mut self,
        cx: &mut Ctx,
        g: &Graph,
        below: &FxHashMap<DefId, Vec<DefId>>,
        mut dynamic: types::Dynamic,
    ) -> bool {
        let fields = std::mem::take(&mut dynamic.fields);
        let mut changed = self.cross_named(cx, g, fields);
        let (stored, error) = self.cross_any_stores(cx, g);
        changed |= stored;
        // An error takes no other property than its fields, whose values cross with the errors: a
        // library's own error as well here, which the program may have stored in.
        if let (Some(w), Some(t), false) = (error, self.error_ty, self.error_fields) {
            self.error_fields = true;
            changed = true;
            let inside = |w: Why| Why { library: true, ..w };
            let mut held = types::Dynamic::default();
            let root = [(
                t,
                Why {
                    library: false,
                    ..w
                },
            )];
            let (mut seen, mut fns) = Default::default();
            types::crossing_fns(cx, &root, below, &mut seen, &mut fns, &mut held);
            let fields = held
                .fields
                .into_iter()
                .map(|(n, w)| (n, inside(w)))
                .collect();
            self.cross_named(cx, g, fields);
            let containers = held.containers.into_iter().map(|(n, w)| (n, inside(w)));
            dynamic.containers.extend(containers);
            dynamic.holders.extend(held.holders.into_iter().map(inside));
        }
        self.cross_filled(g, &dynamic.fields);
        let keyed = (dynamic.fields.into_iter()).map(|(name, w)| {
            let key = w.field.and_then(|(d, i)| field_key(cx, d, i));
            (key.unwrap_or(FieldKey::Name(name)), w)
        });
        for (key, w) in by_name(cx, keyed) {
            for n in g.field_nodes(&key) {
                changed |= self.cross_stored(cx, g, n, w);
            }
        }
        for w in &dynamic.holders {
            super::labels::trace(cx, "DYNAMIC a holder's field", None, w);
        }
        for w in &dynamic.thrown {
            super::labels::trace(cx, "thrown a type's error", None, w);
        }
        self.dynamic.extend(dynamic.holders);
        self.thrown.extend(dynamic.thrown);
        let sent = std::mem::take(&mut self.sent);
        let reads = std::mem::take(&mut self.reads);
        if dynamic.containers.is_empty() && sent.is_empty() && reads.is_empty() {
            return changed;
        }
        let mut held = match self.containers.take() {
            Some(c) => c,
            None => Containers::find(cx, g, below),
        };
        for (name, w) in by_name(cx, dynamic.containers) {
            let put = held.field(&name);
            changed |= self.cross_put(cx, g, put, w, w);
        }
        for (n, w) in sent {
            let Node::Local(d, l) = g.nodes[n] else {
                continue;
            };
            let exact = Why {
                via: Some(g.tys[n]),
                given: None,
                ..w
            };
            let put = held.local(d, l);
            changed |= self.cross_put(cx, g, put, w, exact);
        }
        let mut done = FxHashSet::default();
        for (n, w) in reads {
            for &r in g.reads.get(&n).into_iter().flatten() {
                if done.insert((n, r)) {
                    let put = held.read(r);
                    changed |= self.cross_put(cx, g, put, w, w);
                }
            }
        }
        self.containers = Some(held);
        changed
    }

    /// The functions the program stores in the fields of a function type of crossing objects
    /// cross with them (#6013); an open field's are told by its type, which goes to `fns`. Whether a
    /// flag changed.
    pub(super) fn cross_fn_fields(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        fns: &mut FxHashMap<TyId, Why>,
        dynamic: &mut types::Dynamic,
    ) -> bool {
        let mut changed = false;
        let found = std::mem::take(&mut dynamic.fn_fields);
        for ((key, ty), w) in by_name(cx, found.into_iter().map(|(k, t, w)| ((k, t.0), w))) {
            if !g.fn_fields.is_open(&key) {
                changed |= self.cross_fn_field(g, &key, w);
                continue;
            }
            if fns.get(&TyId(ty)).is_none_or(|old| w.before(old, cx)) {
                fns.insert(TyId(ty), w);
            }
        }
        changed
    }

    /// Node `n` crosses: the functions of the fields read into it do.
    pub(super) fn cross_read_fields(&mut self, g: &Graph, n: usize, w: Why) {
        for key in g.fn_fields.read_into(n) {
            self.cross_fn_field(g, key, w);
        }
    }

    fn cross_fn_field(&mut self, g: &Graph, key: &FieldKey, w: Why) -> bool {
        let mut changed = false;
        for n in g.fn_fields.nodes_of(key) {
            if self.flags[n] & CROSSES == 0 {
                self.set(n, CROSSES, Some(w));
                changed = true;
            }
        }
        changed
    }

    /// What is stored in a member of an `any` crosses with the object, where the graph shows the
    /// object crossing (`m.data = o; o.f = …`).
    /// One that crosses as an error alone (`Why::error`) takes what the errors' fields hold, not each
    /// value stored in an object it may not be: the reason, if there is one in a library, whose
    /// errors' fields don't cross with them (`types::crossing_fns`). Whether a flag changed.
    fn cross_any_stores(&mut self, cx: &Ctx, g: &Graph) -> (bool, Option<Why>) {
        let mut changed = false;
        let mut error = None;
        for s in &g.any_stores {
            if !self.may_add(s.value, None) {
                continue;
            }
            let mut seen = FxHashSet::default();
            let mut work = vec![s.object];
            let mut why = None;
            while let Some(n) = work.pop() {
                if !seen.insert(n) {
                    continue;
                }
                if self.flags[n] & CROSSES != 0 {
                    match self.why[n] {
                        Some(w) if w.error => {
                            if w.library {
                                error = Some(Why { error: false, ..w });
                            }
                        }
                        w => {
                            why = w;
                            break;
                        }
                    }
                }
                work.extend(g.srcs[n].iter().map(|&(m, _)| m));
            }
            if let Some(w) = why {
                changed |= self.cross_stored(cx, g, s.value, w);
            }
        }
        (changed, error)
    }

    /// What the program made dynamic crosses for the reasons in `dynamic` since the last call
    /// (`done`: how many of them and of `thrown` it saw), and for those in `thrown` what it threw.
    /// False when there are none.
    pub(super) fn cross_made(&mut self, cx: &Ctx, g: &Graph, done: &mut (usize, usize)) -> bool {
        // The first reason of the batch, or one that ranks before it: a node keeps the first
        // reason it gets, so one is enough.
        let best = |ws: &[Why]| {
            let rest = ws.iter().copied();
            rest.reduce(|best, w| if w.before(&best, cx) { w } else { best })
        };
        let mut more = false;
        let dynamic = self.dynamic[done.0..].to_vec();
        let threw = self.thrown[done.1..].to_vec();
        *done = (self.dynamic.len(), self.thrown.len());
        // Whole, then what crosses as an error alone.
        for error in [false, true] {
            let of = |ws: &[Why]| -> Vec<Why> {
                ws.iter().filter(|w| w.error == error).copied().collect()
            };
            let any = best(&of(&dynamic));
            let thrown = best(&of(&threw));
            if let Some(w) = &any {
                super::labels::trace(cx, "ALL MADE DYNAMIC crosses", None, w);
            } else if let Some(w) = &thrown {
                super::labels::trace(cx, "ALL THROWN crosses", None, w);
            }
            for d in &g.dynamic {
                let why = any.or(thrown.filter(|_| d.ty.is_none()));
                let (n, Some(why)) = (d.node, why) else {
                    continue;
                };
                if self.may_add(n, Some(why)) {
                    let w = Why {
                        via: None,
                        made_dyn: Some((d.span, d.ty)),
                        ..why
                    };
                    self.flow(cx, g, n, None, w, true);
                }
            }
            // What a promise is rejected with by hand (`reject(f)`) is caught as a thrown value is.
            if let Some(w) = any.or(thrown) {
                for s in g.settles.iter().filter(|s| s.rejects) {
                    self.flow(cx, g, s.node, None, w, false);
                }
            }
            more |= any.is_some() || thrown.is_some();
        }
        more
    }

    /// The value of node `n` crosses: one of a dynamic type that the graph can't trace
    /// (`for (const k of KEPT)` over an `unknown[]`) holds what was made dynamic (#2865), or what
    /// its container does; one it traces crosses where its values come from instead.
    pub(super) fn cross_dynamic(&mut self, cx: &Ctx, g: &Graph, n: usize, w: Why) {
        if g.reads.contains_key(&n) {
            self.reads.push((n, w));
        }
        self.cross_given(cx, g, n, w);
        let ty = g.tys[n];
        let untraced = untraced_value(cx, g, n)
            || g.std_given.contains(&n)
            || g.std_fed.binary_search(&n).is_ok();
        if (untraced || g.opaque[n]) && types::throws_dynamic(cx, ty) {
            super::labels::trace(cx, "thrown value", Some((g.nodes[n], ty)), &w);
            self.thrown.push(w);
        }
        if !untraced || !types::dynamic_root(cx, ty) {
            return;
        }
        // A `catch` variable, or what is thrown on: a value the program threw.
        if g.caught.contains(&n) || matches!(w.made_dyn, Some((_, None))) {
            super::labels::trace(cx, "thrown value", Some((g.nodes[n], ty)), &w);
            self.thrown.push(w);
        } else if matches!(g.nodes[n], Node::Local(..)) && followed(cx, ty) {
            self.sent.push((n, given_by_std(g, n, w)));
        } else {
            super::labels::trace(cx, "DYNAMIC untraced value", Some((g.nodes[n], ty)), &w);
            self.dynamic.push(given_by_std(g, n, w));
        }
    }

    /// A container crosses, with what was `put` in it, for the reason `exact`; not known, anything
    /// made dynamic may be, for the reason `any`.
    fn cross_put(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        put: Option<Vec<usize>>,
        any: Why,
        exact: Why,
    ) -> bool {
        let Some(put) = put else {
            super::labels::trace(cx, "DYNAMIC a container's", None, &any);
            self.dynamic.push(any);
            return false;
        };
        let mut changed = false;
        for n in put {
            changed |= self.cross_stored(cx, g, n, exact);
        }
        changed
    }

    /// The value of node `n`, stored in what crosses, crosses.
    fn cross_stored(&mut self, cx: &Ctx, g: &Graph, n: usize, w: Why) -> bool {
        if !self.may_add(n, Some(w)) || !self.flow(cx, g, n, None, Why { field: None, ..w }, false)
        {
            return false;
        }
        let mut reads = vec![];
        if untraced_field(cx, g, n, &mut reads) {
            self.dynamic.push(w);
        }
        self.reads.extend(reads.into_iter().map(|n| (n, w)));
        true
    }
}

/// The first reason for each name (or field key), in their order.
fn by_name<K: Ord + std::hash::Hash>(
    cx: &Ctx,
    all: impl IntoIterator<Item = (K, Why)>,
) -> Vec<(K, Why)> {
    let mut best: FxHashMap<K, Why> = FxHashMap::default();
    for (name, w) in all {
        let old = best.entry(name).or_insert(w);
        if w.before(old, cx) {
            *old = w;
        }
    }
    let mut out: Vec<_> = best.into_iter().collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
