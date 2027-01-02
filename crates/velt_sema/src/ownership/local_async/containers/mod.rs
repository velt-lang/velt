//! What each container of dynamic values holds (#4713): an `unknown[]`, a `Record<string, any>`, a
//! `Map<string, unknown>`. One that crosses to another task takes what the program put in it
//! ([`Containers::field`], [`Containers::local`]), and not every closure it made dynamic.
//!
//! The places a container can be (a field, by name; a local; a function's result) are grouped:
//! two that may hold one container are one group, whatever the order. A group has the graph nodes
//! of the values put in its containers, and may have *escaped*: gone where the walk doesn't
//! follow, so that anything may be in it. Every use the walk doesn't know is an escape ([`flow`]).
//!
//! The program's bodies are walked once, when a container first crosses. Generic code is followed
//! like any other: a value of a type parameter may be a container.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind};
use crate::extra_keys::twin_of;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, TyId, TyKind};
use crate::type_walk::Walked;

use super::graph::{Graph, Read, Why};
use super::{instances, types};

mod calls;
mod flow;
mod intrinsics;

pub(super) use calls::{given_elements, given_parts, keeps_elements};

/// A place a container can be in.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Place {
    /// A field of the program's types, by its name: one object may be seen as several types.
    Field(String),
    Local(DefId, LocalId),
    Ret(DefId),
}

/// The groups of containers (module docs).
#[derive(Default)]
pub(super) struct Containers {
    places: FxHashMap<Place, usize>,
    /// Union-find: each group's parent.
    parent: Vec<usize>,
    /// Per group: has it escaped?
    escaped: Vec<bool>,
    /// The groups' values put in: a group, and the value's graph node.
    put: Vec<(usize, usize)>,
    /// Locals of a dynamic type holding an element of a group's container (`for (const x of xs)`).
    elems: FxHashMap<(DefId, LocalId), usize>,
    /// The elements read of a group's container, by the function and the expression
    /// ([`reads_element`]).
    reads: FxHashMap<(DefId, Span), usize>,
    /// Locals of a dynamic type holding something else too.
    mixed: FxHashSet<(DefId, LocalId)>,
    /// Any field may be read by a key the walk doesn't know (`o[k]`).
    by_key: bool,
    /// The types whose objects may have keys the type lacks (`crate::extra_keys`), where such keys
    /// are spread into a record (`Graph::spreads_extra`); none if any type's may.
    keepers: Option<FxHashSet<DefId>>,
    /// The types objects of which are made dynamic ([`made_dynamic`]).
    dynamic: FxHashSet<DefId>,
}

impl Containers {
    /// Walks the program's bodies.
    pub(super) fn find(
        cx: &mut Ctx,
        g: &Graph,
        below: &FxHashMap<DefId, Vec<DefId>>,
    ) -> Containers {
        let dynamic = made_dynamic(cx, g, below);
        let mut c = Containers {
            keepers: extra_keepers(cx, g),
            dynamic: if g.spreads_extra {
                dynamic.clone()
            } else {
                FxHashSet::default()
            },
            ..Containers::default()
        };
        // A member of an object made dynamic may be reached by its name through the `any`.
        for &d in &dynamic {
            if let DefInfo::Adt(a) = &cx.info[d.0 as usize] {
                for f in &a.fields {
                    let k = c.place(Place::Field(f.name.clone()));
                    c.escape(k);
                }
            }
        }
        let mut conversions: flow::Conversions = FxHashMap::default();
        for d in &g.dynamic {
            let at = (d.owner, d.span);
            conversions.entry(at).or_default().push(d.node);
        }
        for i in 0..cx.defs.len() {
            let d = DefId(i as u32);
            if std_s_own(cx, d) {
                continue;
            }
            match &cx.defs[i] {
                Some(Def::Fn(f)) => {
                    let Some(info) = cx.try_fn(d) else {
                        continue;
                    };
                    if cx.scopes[info.module].is_std || info.state != BodyState::Done {
                        continue;
                    }
                    let unseen = info.kind == FnKind::Closure
                        || g.held.referenced.contains(&d)
                        || g.dispatched.binary_search_by_key(&d.0, |x| x.0).is_ok()
                        || f.self_ty.is_some_and(
                            |t| matches!(cx.ty.kind(t), TyKind::Adt(a, _) if dynamic.contains(a)),
                        );
                    flow::function(cx, g, &mut c, &conversions, (d, f), unseen);
                }
                Some(Def::Global(gd)) if !g.fn_fields.containers.is_empty() => {
                    flow::global(cx, g, &mut c, &conversions, &gd.init)
                }
                Some(Def::Adt(_)) => flow::initializers(cx, g, &mut c, &conversions, d),
                _ if !g.fn_fields.containers.is_empty() => match &cx.info[i] {
                    DefInfo::Adt(_) => flow::initializers(cx, g, &mut c, &conversions, d),
                    DefInfo::Global(gi) if !cx.scopes[gi.module].is_std => {
                        if let Some(init) = &gi.init {
                            flow::global(cx, g, &mut c, &conversions, init);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        c
    }

    /// The nodes of what the program put in the containers a field named `name` holds; none if
    /// anything may be in them.
    pub(super) fn field(&mut self, name: &str) -> Option<Vec<usize>> {
        if self.by_key {
            return None;
        }
        let k = self.place(Place::Field(name.to_string()));
        self.puts(k)
    }

    /// [`Self::field`], for the container that local `l` of function `d` holds.
    pub(super) fn local(&mut self, d: DefId, l: LocalId) -> Option<Vec<usize>> {
        self.read(Read::Local(d, l))
    }

    /// [`Self::field`], for the container whose element `r` reads.
    pub(super) fn read(&mut self, r: Read) -> Option<Vec<usize>> {
        let k = match r {
            Read::At(d, at) => *self.reads.get(&(d, at))?,
            Read::Local(d, l) if self.mixed.contains(&(d, l)) => return None,
            Read::Local(d, l) => match self.elems.get(&(d, l)) {
                Some(&k) => k,
                // One that may be `null` is taken as a container of one.
                None => *self.places.get(&Place::Local(d, l))?,
            },
        };
        if self.by_key {
            return None;
        }
        self.puts(k)
    }

    fn puts(&mut self, k: usize) -> Option<Vec<usize>> {
        let r = self.root(k);
        if self.escaped[r] {
            return None;
        }
        let mut nodes = vec![];
        for i in 0..self.put.len() {
            let (p, n) = self.put[i];
            if self.root(p) == r {
                nodes.push(n);
            }
        }
        nodes.sort_unstable();
        nodes.dedup();
        Some(nodes)
    }

    /// May an object of type `t` have keys that `t` lacks?
    fn keeps_keys(&self, cx: &Ctx, t: TyId) -> bool {
        match (&self.keepers, cx.ty.kind(t)) {
            (Some(keepers), TyKind::Adt(d, _)) => {
                keepers.contains(d) || twin_of(cx, *d).is_some_and(|t| keepers.contains(&t))
            }
            _ => true,
        }
    }

    fn fresh(&mut self) -> usize {
        self.parent.push(self.parent.len());
        self.escaped.push(false);
        self.parent.len() - 1
    }

    fn place(&mut self, p: Place) -> usize {
        if let Some(&k) = self.places.get(&p) {
            return k;
        }
        let k = self.fresh();
        self.places.insert(p, k);
        k
    }

    fn root(&mut self, mut k: usize) -> usize {
        while self.parent[k] != k {
            self.parent[k] = self.parent[self.parent[k]];
            k = self.parent[k];
        }
        k
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.parent[b] = a;
            self.escaped[a] |= self.escaped[b];
        }
    }

    fn escape(&mut self, k: usize) {
        let r = self.root(k);
        self.escaped[r] = true;
    }
}

/// [`Containers::keepers`].
fn extra_keepers(cx: &mut Ctx, g: &Graph) -> Option<FxHashSet<DefId>> {
    if !g.spreads_extra {
        return Some(FxHashSet::default());
    }
    // Which objects a write through a view adds a field to is only known later
    // (`crate::view_refusal`).
    let views = cx.object_impls.views.extends;
    (!views).then(|| {
        crate::view_refusal::early::told_all_fields(cx);
        crate::body::lazy_std::live_keepers(cx)
    })
}

/// The classes and object types whose objects the program makes dynamic, or holds in a value it
/// makes dynamic.
fn made_dynamic(cx: &mut Ctx, g: &Graph, below: &FxHashMap<DefId, Vec<DefId>>) -> FxHashSet<DefId> {
    let mut roots = vec![];
    let mut done = FxHashSet::default();
    for c in &g.dynamic {
        if done.insert((c.owner, c.from)) {
            for t in instances(cx, g, c.owner, c.from) {
                roots.push((t, Why::at(c.span)));
            }
        }
    }
    let (mut seen, mut fns) = (FxHashMap::default(), FxHashMap::default());
    let dynamic = &mut types::Dynamic::default();
    types::crossing_fns(cx, &roots, below, &mut seen, &mut fns, dynamic);
    let mut out = FxHashSet::default();
    for t in seen.keys() {
        if let TyKind::Adt(d, _) = cx.ty.kind(*t) {
            out.insert(*d);
            out.extend(below.get(d).into_iter().flatten());
        }
    }
    out
}

/// May a value of type `t` be a container the walk follows? One of a type parameter may.
pub(super) fn followed(cx: &Ctx, t: TyId) -> bool {
    followed_in(cx, t, &mut Walked::default())
}

fn followed_in(cx: &Ctx, t: TyId, walked: &mut Walked<()>) -> bool {
    // A type walked before isn't: the first one that is ends the walk.
    if walked.known(t).is_some() {
        return false;
    }
    let mut part = |p: TyId| types::is_dynamic(cx, p) || followed_in(cx, p, walked);
    if types::is_dynamic(cx, t) {
        return false;
    }
    if let Some(members) = types::union_members(cx, t) {
        return (members.into_iter()).any(part);
    }
    let found = match cx.ty.kind(t) {
        TyKind::Param(_) | TyKind::Op(..) => true,
        TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) | TyKind::Option(..) => {
            (crate::types::contents(cx.ty.kind(t)).into_iter()).any(part)
        }
        TyKind::Adt(d, args) => std_type(cx, *d) && args.iter().any(|&p| part(p)),
        _ => false,
    };
    walked.done(t, ());
    found
}

/// Does `e` read an element of a container of dynamic values: one the walk may follow?
pub(super) fn reads_element(cx: &Ctx, e: &Expr) -> bool {
    if !is_element(cx, e.ty) {
        return false;
    }
    match &e.kind {
        E::Index { base, .. } => followed(cx, base.ty),
        E::Field { base, .. } => {
            matches!(cx.ty.kind(base.ty), TyKind::Tuple(_)) && followed(cx, base.ty)
        }
        E::Call {
            callee: Callee::Def(f, _),
            args,
        } => calls::gives_element(cx, *f, args),
        E::Call {
            callee:
                Callee::Intrinsic(Intrinsic::ArrayPop | Intrinsic::ArrayRemove | Intrinsic::ArrayTake),
            args,
        } => (args.first()).is_some_and(|xs| followed(cx, xs.ty)),
        _ => false,
    }
}

/// Is `t` a dynamic type, or one that may be `null`?
pub(super) fn is_element(cx: &Ctx, t: TyId) -> bool {
    let t = match cx.ty.kind(t) {
        TyKind::Option(x, _) => *x,
        _ => t,
    };
    types::is_dynamic(cx, t)
}

/// Is `d` a function or a type of std's unit, which the walk leaves out? Told without reading it: reading all
/// of them took 70 ms of a small program's check by the unit.
fn std_s_own(cx: &Ctx, d: DefId) -> bool {
    use crate::units::{kind, Stage, NO_MODULE};
    cx.units_stage == Stage::App
        && !cx.shared_shapes.contains(&d)
        && matches!(cx.unit_sums.places.get(d.0 as usize), Some((kind::FN | kind::ADT, m))
            if m != NO_MODULE && cx.modules.get(m as usize).is_some_and(|m| m.is_std))
}

/// Is `d` a class or object type of std?
pub(super) fn std_type(cx: &Ctx, d: DefId) -> bool {
    matches!(&cx.info[d.0 as usize], DefInfo::Adt(a) if cx.scopes[a.module].is_std)
}
