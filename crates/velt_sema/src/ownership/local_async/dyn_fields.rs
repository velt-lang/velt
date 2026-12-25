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
    /// What the program stores in the dynamic fields of crossing objects crosses with them; whether
    /// a flag changed.
    pub(super) fn cross_fields(
        &mut self,
        cx: &mut Ctx,
        g: &Graph,
        below: &FxHashMap<DefId, Vec<DefId>>,
        dynamic: types::Dynamic,
    ) -> bool {
        let mut changed = false;
        self.cross_filled(g, &dynamic.fields);
        let keyed = (dynamic.fields.into_iter()).map(|(name, w)| {
            let key = w.field.and_then(|(d, i)| field_key(cx, d, i));
            (key.unwrap_or(FieldKey::Name(name)), w)
        });
        for (key, w) in by_name(cx, keyed) {
            for n in g.field_nodes(&key) {
                super::trace::next(None, || {
                    format!(
                        "is stored in the field {key:?} of an object that crosses, in a `{}`",
                        w.via.map_or("?".into(), |t| cx.display(t))
                    )
                });
                changed |= self.cross_stored(cx, g, n, w);
            }
        }
        changed |= self.cross_any_stores(cx, g);
        for w in &dynamic.holders {
            super::trace::dynamic(None, w, || {
                format!(
                    "a field {:?} holding dynamic values some way, reached from a crossing `{}`",
                    w.field,
                    w.via.map_or("?".into(), |t| cx.display(t))
                )
            });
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
                super::trace::next(None, || {
                    format!("is stored in the function field {key:?} of an object that crosses")
                });
                self.set(n, CROSSES, Some(w));
                changed = true;
            }
        }
        changed
    }

    /// What is stored in a member of an `any` crosses with the object, where the graph shows the
    /// object crossing (`m.data = o; o.f = …`).
    fn cross_any_stores(&mut self, cx: &Ctx, g: &Graph) -> bool {
        let mut changed = false;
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
                    // What a member of it holds is no error alone.
                    why = self.why[n].map(|w| Why { error: false, ..w });
                    break;
                }
                work.extend(g.srcs[n].iter().map(|&(m, _)| m));
            }
            if let Some(w) = why {
                super::trace::next(None, || {
                    "is stored in a member of an `any` that crosses".into()
                });
                changed |= self.cross_stored(cx, g, s.value, w);
            }
        }
        changed
    }

    /// What the program made dynamic crosses for the reasons in `dynamic` since the last call
    /// (`done`: how many of them it saw). False when there are none.
    pub(super) fn cross_made(&mut self, cx: &Ctx, g: &Graph, done: &mut usize) -> bool {
        // The first reason of the batch, or one that ranks before it: a node keeps the first
        // reason it gets, so one is enough.
        let best = |ws: &[Why]| {
            let rest = ws.iter().copied();
            rest.reduce(|best, w| if w.before(&best, cx) { w } else { best })
        };
        let mut more = false;
        let dynamic = self.dynamic[*done..].to_vec();
        *done = self.dynamic.len();
        // Whole, then what crosses as an error alone.
        for error in [false, true] {
            let of = |ws: &[Why]| -> Vec<Why> {
                ws.iter().filter(|w| w.error == error).copied().collect()
            };
            let any = best(&of(&dynamic));
            for d in &g.dynamic {
                let (n, Some(why)) = (d.node, any) else {
                    continue;
                };
                if self.may_add(n, Some(why)) {
                    let w = Why {
                        via: None,
                        made_dyn: Some((d.span, d.ty)),
                        ..why
                    };
                    super::trace::made_dynamic(&why);
                    self.flow(cx, g, n, None, w, true);
                }
            }
            // What a promise is rejected with by hand (`reject(f)`) is caught as a thrown value is.
            if let Some(w) = any {
                for s in g.settles.iter().filter(|s| s.rejects) {
                    super::trace::made_dynamic(&w);
                    self.flow(cx, g, s.node, None, w, false);
                }
            }
            more |= any.is_some();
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
            self.thrown.push(w);
        }
        if !untraced || !types::dynamic_root(cx, ty) {
            return;
        }
        // A `catch` variable, or what is thrown on: a value the program threw.
        if g.caught.contains(&n) || matches!(w.made_dyn, Some((_, None))) {
            self.thrown.push(w);
        } else if matches!(g.nodes[n], Node::Local(..)) && followed(cx, ty) {
            self.sent.push((n, given_by_std(g, n, w)));
        } else {
            let w = given_by_std(g, n, w);
            super::trace::dynamic(Some(n), &w, || {
                "a dynamic value the graph cannot trace crosses:".into()
            });
            self.dynamic.push(w);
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
            super::trace::dynamic(None, &any, || {
                format!(
                    "what is put in a crossing container is not known ({:?}, `{}`)",
                    any.field,
                    any.via.map_or("?".into(), |t| cx.display(t))
                )
            });
            self.dynamic.push(any);
            return false;
        };
        let mut changed = false;
        for n in put {
            super::trace::next(None, || {
                format!(
                    "is put in a container that crosses (`{}`)",
                    exact.via.map_or("?".into(), |t| cx.display(t))
                )
            });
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
            super::trace::dynamic(Some(n), &w, || {
                "a stored dynamic value the graph cannot trace:".into()
            });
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
