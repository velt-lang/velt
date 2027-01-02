//! Calls of a value of type `any` (#4696): where the graph shows what was made the `any`
//! (`const f: any = resolve`, `const o: any = { go: resolve }`), a function that is it, or that it
//! holds, whose parameter crosses makes the argument at that position cross, as
//! `super::call_sites` does for the calls through function values, which have a type to match. A
//! method called through an `any` whose origin the graph doesn't show (a property read, what an
//! unknown caller passes) may be the method or function field of that name of any value the
//! program makes dynamic (#4713); a value of a class may be of a class extending it.

use std::collections::hash_map::Entry;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::graph::{untraced_field, Graph, Node, CROSSES};
use super::{instances, types, Propagation};

/// What the calls of an `any` may reach, found once.
#[derive(Default)]
pub(super) struct Untyped {
    /// Per call of [`Graph::untyped_calls`].
    made: Option<Vec<Made>>,
    /// [`Propagation::crossing`] when this last looked.
    seen: Option<usize>,
    /// [`outside_values`], found once.
    outside: Option<FxHashMap<DefId, Vec<TyId>>>,
}

/// What the values made the `any` of one call hold.
#[derive(Default)]
struct Made {
    /// The function types.
    fns: Vec<TyId>,
    /// The classes and object types, whose methods a call by name reaches.
    adts: FxHashSet<DefId>,
    /// The functions a module constant holds, or an object in it.
    named: FxHashSet<DefId>,
}

impl Made {
    fn is_empty(&self) -> bool {
        self.fns.is_empty() && self.adts.is_empty() && self.named.is_empty()
    }

    /// The value may be any of `all`, whose method or field `name` is called.
    fn add_named(&mut self, cx: &Ctx, all: &Made, name: &str) {
        self.adts.extend(all.adts.iter().copied());
        for d in &all.adts {
            let Some(a) = cx.adt(*d) else { continue };
            let t = a.fields.iter().find(|f| f.name == name).map(|f| f.ty);
            self.fns.extend(t.filter(|t| types::fn_like(cx, *t)));
        }
    }
}

impl Untyped {
    /// Makes the arguments of the calls of an `any` cross that a function it may be lets cross;
    /// whether a flag changed.
    pub(super) fn crossing_args(
        &mut self,
        cx: &mut Ctx,
        g: &Graph,
        p: &mut Propagation,
        below: &FxHashMap<DefId, Vec<DefId>>,
    ) -> bool {
        if g.untyped_calls.is_empty() || self.seen == Some(p.crossing) {
            return false;
        }
        self.seen = Some(p.crossing);
        let made = self.made.get_or_insert_with(|| {
            let mut all = None;
            let known = &mut Known::default();
            (g.untyped_calls.iter())
                .map(|c| {
                    let mut m = made(cx, g, &[c.callee], below, known);
                    if let (Some(name), true) = (&c.name, untraced(cx, g, c.callee)) {
                        let all = all.get_or_insert_with(|| made_dynamic(cx, g, below, known));
                        m.add_named(cx, all, name);
                    }
                    m
                })
                .collect()
        });
        if made.iter().all(Made::is_empty) {
            return false;
        }
        let outside = self.outside.get_or_insert_with(|| outside_values(cx));
        let mut changed = false;
        for (n, node) in g.nodes.iter().enumerate() {
            let Node::Local(d, local) = *node else {
                continue;
            };
            if p.flags[n] & CROSSES == 0 {
                continue;
            }
            let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
                continue;
            };
            let (method, skip) = match f.self_ty {
                Some(t) => (Some(t), 1),
                None => (None, f.captures.len()),
            };
            let declared = f.params.get(skip..).unwrap_or_default();
            let Some(k) = declared.iter().position(|p| p.local == local) else {
                continue;
            };
            let name = method.map(|_| short_name(&f.name).to_string());
            let pty = declared[k].ty;
            if !types::may_hold_fn(cx, pty) {
                continue;
            }
            let mut tys: Option<Vec<TyId>> = None;
            for (call, made) in g.untyped_calls.iter().zip(made.iter()) {
                // The arguments of a spread are one array.
                let a = match call.spread {
                    true => call.args.first(),
                    false => call.args.get(k),
                };
                let Some(&a) = a else { continue };
                if !p.may_add(a, p.why[n]) {
                    continue;
                }
                let reached = match method {
                    // A call of the value itself calls no method of it.
                    Some(t) => {
                        call.method
                            && matches!(cx.ty.kind(t), TyKind::Adt(c, _) if made.adts.contains(c))
                            && (call.name.is_none() || call.name == name)
                    }
                    None => {
                        made.named.contains(&d)
                            || !made.fns.is_empty() && {
                                let lit = g.ids.get(&Node::Lit(d));
                                let tys = tys.get_or_insert_with(|| {
                                    let mut tys = value_types(cx, g, outside, d);
                                    if let Some(&i) = lit {
                                        // The declared parameter may be T. Ask about the same
                                        // instance that may be called: a resolver of void takes
                                        // no function, even when the argument is an `any`.
                                        tys.retain(|&t| {
                                            let TyKind::FnPtr { params, .. } = cx.ty.kind(t) else {
                                                return true;
                                            };
                                            params.get(k).is_none_or(|&a| types::carries_fn(cx, a))
                                                && !p.settles_here(cx, i, n, t)
                                        });
                                    }
                                    tys
                                });
                                tys.iter().any(|&t| {
                                    made.fns.iter().any(|&m| {
                                        types::may_be(cx, t, m)
                                            && !lit.is_some_and(|&i| p.settles_here(cx, i, n, m))
                                    })
                                })
                            }
                    }
                };
                if !reached {
                    continue;
                }
                let w = match p.why[n] {
                    Some(w) => match w.step(false, Some((call.span, call.home))) {
                        Some(w) => Some(w),
                        None => continue,
                    },
                    None => None,
                };
                changed |= p.flow_from(cx, g, a, n, w);
            }
        }
        changed
    }
}

/// The types function `d` has as a value: a closure's in its function's instantiations, a named
/// function's where it is used; either's in a field's or a module constant's initializer
/// (`outside`), which the graph doesn't walk.
fn value_types(
    cx: &mut Ctx,
    g: &Graph,
    outside: &FxHashMap<DefId, Vec<TyId>>,
    d: DefId,
) -> Vec<TyId> {
    let mut tys = match g.ids.get(&Node::Lit(d)) {
        Some(&lit) => instances(cx, g, d, g.tys[lit]),
        None => (g.fn_values.iter())
            .filter(|(v, _)| *v == d)
            .map(|(_, t)| *t)
            .collect(),
    };
    tys.extend(outside.get(&d).into_iter().flatten().copied());
    tys
}

/// The types functions have as values outside any function body: in a field's initializer
/// (`send: (f: () => void) => void = sendIt`) or a module constant's.
fn outside_values(cx: &Ctx) -> FxHashMap<DefId, Vec<TyId>> {
    let mut out = OutsideValues(FxHashMap::default());
    for i in crate::body::lazy_std::walked(cx, cx.info.len()) {
        match &cx.info[i] {
            DefInfo::Global(gi) => {
                if let Some(init) = &gi.init {
                    walk::expr(init, &mut out);
                }
            }
            DefInfo::Adt(a) => {
                let defaults = a.fields.iter().filter_map(|f| f.default.as_ref());
                for v in defaults.chain(a.redefined.iter().filter_map(|r| r.init.as_ref())) {
                    walk::expr(v, &mut out);
                }
            }
            _ => {}
        }
    }
    out.0
}

/// The functions an initializer names or makes, with their types there.
struct OutsideValues(FxHashMap<DefId, Vec<TyId>>);

impl Visit for OutsideValues {
    fn expr(&mut self, e: &Expr) {
        if let E::FnRef(d, _) | E::Closure(d) = &e.kind {
            self.0.entry(*d).or_default().push(e.ty);
        }
    }
}

/// May the `any` in node `callee` be one the graph doesn't show the origin of (an element, a
/// property of an `any`, what an unknown caller passes)?
fn untraced(cx: &Ctx, g: &Graph, callee: usize) -> bool {
    let mut reads = vec![];
    untraced_field(cx, g, callee, &mut reads) || !reads.is_empty()
}

/// What all the values the program makes dynamic hold.
fn made_dynamic(
    cx: &mut Ctx,
    g: &Graph,
    below: &FxHashMap<DefId, Vec<DefId>>,
    known: &mut Known,
) -> Made {
    let nodes: Vec<usize> = g.dynamic.iter().map(|d| d.node).collect();
    made(cx, g, &nodes, below, known)
}

/// What values of some types hold, by those types: most calls of an `any` in a program may be of the
/// same values, as those a parameter of one function is given.
type Known = FxHashMap<Vec<TyId>, (Vec<TyId>, FxHashSet<DefId>)>;

/// What the values made the `any` in the nodes `of` hold: those the graph's edges lead back to.
fn made(
    cx: &mut Ctx,
    g: &Graph,
    of: &[usize],
    below: &FxHashMap<DefId, Vec<DefId>>,
    known: &mut Known,
) -> Made {
    let mut seen = FxHashSet::default();
    let mut work = of.to_vec();
    let mut roots = vec![];
    let mut named = FxHashSet::default();
    while let Some(n) = work.pop() {
        if !seen.insert(n) {
            continue;
        }
        if let Node::Dyn(k) = g.nodes[n] {
            let c = g.dynamic[k as usize];
            roots.extend(instances(cx, g, c.owner, c.from));
            // One dynamic type made another (`u as any` of an `unknown`): what was made the first.
            if !types::is_dynamic(cx, c.from) {
                continue;
            }
        }
        if let Node::Global(d) = g.nodes[n] {
            let init = match (&cx.defs[d.0 as usize], &cx.info[d.0 as usize]) {
                (Some(Def::Global(gd)), _) => Some(&gd.init),
                (_, DefInfo::Global(gi)) => gi.init.as_ref(),
                _ => None,
            };
            if let Some(init) = init {
                walk::expr(init, &mut Init(&mut named, &mut roots));
            }
        }
        work.extend(g.srcs[n].iter().map(|&(s, _)| s));
    }
    if roots.is_empty() {
        return Made {
            named,
            ..Made::default()
        };
    }
    roots.sort_unstable_by_key(|t| t.0);
    roots.dedup();
    let (fns, adts) = match known.entry(roots) {
        Entry::Occupied(e) => e.get().clone(),
        Entry::Vacant(e) => {
            let held = held_by(cx, e.key(), below);
            e.insert(held).clone()
        }
    };
    Made { fns, adts, named }
}

/// The function types values of the types `roots` hold, and the classes and object types whose
/// methods one of them has.
fn held_by(
    cx: &mut Ctx,
    roots: &[TyId],
    below: &FxHashMap<DefId, Vec<DefId>>,
) -> (Vec<TyId>, FxHashSet<DefId>) {
    let (mut fns, seen) = types::crossing_types(cx, roots, below);
    let mut adts = FxHashSet::default();
    for t in seen {
        let TyKind::Adt(m, _) = cx.ty.kind(t) else {
            continue;
        };
        // A value of a class's type may be of a class extending it, whose override is called.
        let subs = below.get(m).into_iter().flatten();
        for &c in std::iter::once(m).chain(subs) {
            // A class's methods are its base classes' too.
            let mut d = Some(c);
            while let Some(c) = d {
                if !adts.insert(c) {
                    break;
                }
                d = (cx.adt(c).and_then(|a| a.base)).and_then(|b| match cx.ty.kind(b) {
                    TyKind::Adt(b, _) => Some(*b),
                    _ => None,
                });
            }
        }
    }
    fns.sort_unstable_by_key(|t| t.0);
    (fns, adts)
}

/// The functions an initializer names or makes, and the values it makes dynamic.
struct Init<'a>(&'a mut FxHashSet<DefId>, &'a mut Vec<TyId>);

impl Visit for Init<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::FnRef(d, _) | E::Closure(d) => {
                self.0.insert(*d);
            }
            E::ToDyn { expr, .. } => self.1.push(expr.ty),
            _ => {}
        }
    }
}

/// A method's own name in its definition's (`Sender.put`, with `#n` for one of several).
fn short_name(full: &str) -> &str {
    let full = full.split('#').next().unwrap_or(full);
    full.rsplit(['.', ':']).next().unwrap_or(full)
}
