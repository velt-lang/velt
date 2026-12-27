//! What the fields of a live class demand (`live.rs` `live_types_of`): the weak core for a `weak`
//! one, the cycle collector where its objects may form a cycle that a collection can walk.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::{Construct, ConstructSet};

use super::constructs::{def_name, PROXY_CLASS};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, Def, DefId, Param, TyId, TyKind};
use crate::ownership::components;

/// How much was live when a cycle was last asked for: classes, implementations and types held as
/// `any`, then what a conversion of an `any` or a closure adds ([`note_cycles`]).
pub(super) type Asked = ((usize, usize, usize), (usize, usize, bool, ConstructSet));

/// What the walk for a cycle goes over.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Node {
    Class(DefId),
    /// The environments of the closures a value of this function type may be ([`Shape::fits`]): the
    /// type does not say which.
    Fn(TyId),
    /// The environment of this closure.
    Closure(DefId),
}

/// The parameters and the result of a function type, as far as a conversion between function types
/// keeps them.
struct Shape {
    params: Vec<Rough>,
    /// How many of them a call has to give: those after may be left out.
    needed: usize,
    /// The last one takes any number.
    rest: bool,
    ret: Rough,
}

/// A type that converts to no other of these; `Any` is every type that may.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rough {
    Number,
    Text,
    Bool,
    Any,
}

impl Rough {
    fn of(cx: &Ctx, t: TyId) -> Rough {
        match cx.ty.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) => Rough::Number,
            TyKind::Str => Rough::Text,
            TyKind::Bool => Rough::Bool,
            _ => Rough::Any,
        }
    }

    fn meets(self, other: Rough) -> bool {
        self == other || self == Rough::Any || other == Rough::Any
    }
}

impl Shape {
    fn of(cx: &Ctx, params: &[TyId], ret: TyId, rest: bool) -> Shape {
        // An array may be a rest parameter, which the definition of a closure doesn't say.
        let leaves_out = |t: &TyId| matches!(cx.ty.kind(*t), TyKind::Option(..) | TyKind::Array(_));
        let out = params.iter().rev().take_while(|t| leaves_out(t)).count();
        Shape {
            params: params.iter().map(|&p| Rough::of(cx, p)).collect(),
            needed: params.len() - out,
            rest,
            ret: Rough::of(cx, ret),
        }
    }

    /// May a closure of this shape be a value of a function type of shape `of`: one whose calls
    /// give more takes it too.
    fn fits(&self, of: &Shape) -> bool {
        // What a rest parameter gives, each of the closure's from there on may get.
        let given = of.params.len() - usize::from(of.rest);
        let mut both = self.params.iter().zip(&of.params[..given]);
        (of.rest || self.needed <= given)
            && both.all(|(a, b)| a.meets(*b))
            && self.ret.meets(of.ret)
    }
}

/// Notes the types that `d` captures, if it is a closure.
pub(super) fn note_captures(cx: &mut Ctx, d: DefId) {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return;
    };
    let locals = (f.captures.iter()).map(|c| &f.body.locals[c.inner.0 as usize]);
    let held: Vec<TyId> = locals.filter(|l| !l.weak).map(|l| l.ty).collect();
    if !held.is_empty() {
        cx.lazy.live.captured.insert(d, held);
    }
}

/// Notes whether the program's own code converts an `any` to a type that leads to a function type.
pub(super) fn note_conversions(cx: &mut Ctx, conversions: &[TyId]) {
    if !cx.lazy.live.functions_from_any && conversions.iter().any(|&t| leads_to_function(cx, t)) {
        cx.lazy.live.functions_from_any = true;
    }
}

fn leads_to_function(cx: &Ctx, t: TyId) -> bool {
    let (mut todo, mut met) = (vec![t], FxHashSet::default());
    while let Some(t) = todo.pop() {
        if !met.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t);
        match kind {
            TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_) => return true,
            TyKind::Adt(d, _) => {
                let fields = cx.adt(*d).into_iter().flat_map(|a| &a.fields);
                todo.extend(fields.map(|f| f.ty));
            }
            _ => {}
        }
        todo.extend(crate::types::contents(kind));
    }
    false
}

/// Notes the constructs that the fields of the live type `d` demand.
pub(super) fn note_class(cx: &mut Ctx, d: DefId) {
    // A `weak` field's reads, writes and drop call the weak core's hooks (`weak_fields`).
    if (cx.adt(d)).is_some_and(|a| a.fields.iter().any(|f| f.weak)) {
        cx.lazy.live.present |= Construct::Weak.bit();
    }
}

/// What the walk of live code demands once it stands still: the hooks of extra keys, and the
/// cycle collector.
pub(super) fn note_demand(cx: &mut Ctx) {
    super::extra_keys::note_demand(cx);
    note_cycles(cx);
}

/// Notes the cycle collector where a live class is on a cycle of classes, whose objects lowering
/// may track (velt_vir `boxing/cycles_walked.rs`), or a cycle goes through a dynamic value. Asked
/// once the walk of live code stands still, and again when there is more: a subclass or an
/// implementation found later may close a cycle of classes met before.
fn note_cycles(cx: &mut Ctx) {
    // The collector is for lowering alone and gives no diagnostic: a check nothing lowers
    // (`velt check`) neither loads its modules nor checks them.
    if cx.lazy.live.present & Construct::Cycles.bit() != 0 || !crate::body::lazy_std::lowers(cx) {
        return;
    }
    if cx.units_walk.settled.no_collector {
        return;
    }
    let live = &cx.lazy.live;
    let now = (
        (live.adts.len(), cx.impls.len(), cx.lazy.dyn_held.len()),
        (
            live.extra_targets.len(),
            live.captured.len(),
            live.functions_from_any,
            live.present,
        ),
    );
    if std::mem::replace(&mut cx.lazy.live.cycles_asked, now) == now {
        return;
    }
    let held_by = Implementers::new(cx);
    if on_cycle(cx, &held_by) || through_dynamic(cx, &held_by) {
        cx.lazy.live.present |= Construct::Cycles.bit();
    }
}

/// Does a cycle go through a dynamic value: one of the classes whose objects live code puts into an
/// `any`, or a class those lead to, holds an `any` itself, which may hold any of them, or an object
/// that keeps one ([`keeps_source`])?
fn through_dynamic(cx: &Ctx, held_by: &Implementers) -> bool {
    // An `any` converted to another holds nothing by itself.
    let itself = |&t: &TyId| cx.dynamic(cx.ty.opt_payload(t).unwrap_or(t)).is_some();
    let held = cx.lazy.dyn_held.iter().copied();
    let held: Vec<TyId> = held.filter(|t| !itself(t)).collect();
    let (mut todo, dynamic) = classes_in(cx, held_by, held);
    if dynamic {
        // A record, an array or an object literal with an `any` in it: it may be put into itself.
        return true;
    }
    let mut met = FxHashSet::default();
    while let Some(d) = todo.pop() {
        if !met.insert(d) {
            continue;
        }
        let (more, dynamic) = held_by_node(cx, held_by, d);
        if dynamic {
            return true;
        }
        todo.extend(more);
    }
    false
}

/// May an object of the object type `d` keep the object it was converted from, as an `any`: for its
/// extra keys (`extra_keys.rs`), or as a view of it? A type parameter converted to stands for any
/// object type.
fn keeps_source(cx: &Ctx, d: DefId) -> bool {
    let live = &cx.lazy.live;
    live.present & (Construct::ExtraKeys.bit() | Construct::View.bit()) != 0
        && cx.adt(d).is_some_and(|a| a.kind != AdtKind::Class)
        && (live.extra_targets.iter()).any(|&t| match cx.ty.kind(t) {
            TyKind::Adt(a, _) => *a == d,
            _ => true,
        })
}

fn is_class(cx: &Ctx, d: DefId) -> bool {
    cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class)
}

/// The program's live types that implement each interface: what a value of it may hold. Not std's
/// own: nearly every program has iterators that hold iterators, which make no cycle by themselves.
struct Implementers(FxHashMap<DefId, Vec<TyId>>);

impl Implementers {
    fn new(cx: &Ctx) -> Implementers {
        let mut of: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
        for imp in &cx.impls {
            let TyKind::Adt(d, _) = cx.ty.kind(imp.ty) else {
                continue;
            };
            let own = cx.adt(*d).is_some_and(|a| !cx.modules[a.module].is_std);
            if own && cx.lazy.live.adts.contains(d) {
                of.entry(imp.iface).or_default().push(imp.ty);
            }
        }
        Implementers(of)
    }
}

/// Is a live class on a cycle of what objects and closures hold ([`held_by_node`])? A cycle of
/// closures alone is none that a collection starts from.
fn on_cycle(cx: &Ctx, held_by: &Implementers) -> bool {
    let mut nodes: Vec<Node> = (cx.lazy.live.adts.iter().copied())
        .filter(|&d| is_class(cx, d))
        .map(Node::Class)
        .collect();
    let mut at: FxHashMap<Node, u32> = nodes.iter().copied().zip(0..).collect();
    let mut edges: Vec<Vec<u32>> = vec![];
    while let Some(&n) = nodes.get(edges.len()) {
        let mut to = vec![];
        for c in held_by_node(cx, held_by, n).0 {
            // The `Proxy` class holds its target as an `any`, which may be what holds the proxy.
            if matches!(c, Node::Class(d) if def_name(cx, d).as_deref() == Some(PROXY_CLASS)) {
                return true;
            }
            to.push(*at.entry(c).or_insert_with(|| {
                nodes.push(c);
                nodes.len() as u32 - 1
            }));
        }
        edges.push(to);
    }
    let (of, count) = components(&edges);
    let mut size = vec![0; count];
    of.iter().for_each(|&c| size[c as usize] += 1);
    (nodes.iter().zip(&edges).zip(0u32..)).any(|((n, to), i)| {
        matches!(n, Node::Class(_)) && (size[of[i as usize] as usize] > 1 || to.contains(&i))
    })
}

/// What `n` holds by a reference that a collection follows, and whether one may hold a dynamic
/// value: a class's objects ([`held_classes`]), or what closures capture.
fn held_by_node(cx: &Ctx, held_by: &Implementers, n: Node) -> (Vec<Node>, bool) {
    let captured = &cx.lazy.live.captured;
    match n {
        Node::Class(d) => held_classes(cx, held_by, d),
        Node::Closure(d) => {
            let held = captured.get(&d).cloned().unwrap_or_default();
            classes_in(cx, held_by, held)
        }
        Node::Fn(t) => {
            let TyKind::FnPtr {
                params, ret, rest, ..
            } = cx.ty.kind(t)
            else {
                return (vec![], false);
            };
            let of = Shape::of(cx, params, *ret, *rest);
            // One that comes out of an `any` may be any closure that went into one.
            let any_fits = cx.lazy.live.functions_from_any;
            let fits = |d: DefId| match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => {
                    // What it captures are parameters of its body too, not of its type.
                    let captured = |p: &&Param| f.captures.iter().any(|c| c.inner == p.local);
                    let own = f.params.iter().filter(|p| !captured(p));
                    let own: Vec<TyId> = own.map(|p| p.ty).collect();
                    Shape::of(cx, &own, f.ret, false).fits(&of)
                }
                _ => true,
            };
            let fitting = (captured.iter()).filter(|(&d, _)| any_fits || fits(d));
            let held = fitting.flat_map(|(_, held)| held.iter().copied()).collect();
            classes_in(cx, held_by, held)
        }
    }
}

/// The classes whose objects an object of exactly the class `d` may hold by a reference that a
/// collection follows: those the types of its fields and of its base classes' name
/// ([`classes_in`]), but for a `weak` field's, and whether one may hold a dynamic value. None for a
/// class std marks `@acyclic()`, nor for what holds an error's `cause` in a program that gives none:
/// every error class has that field, and its `unknown` may hold any object.
fn held_classes(cx: &Ctx, held_by: &Implementers, d: DefId) -> (Vec<Node>, bool) {
    if crate::decorators::acyclic::marked(cx, d)
        || crate::names_cause::holds_no_written_cause(cx, d)
    {
        return (vec![], false);
    }
    let mut tys: Vec<TyId> = vec![];
    let mut chain = cx.adt(d);
    while let Some(a) = chain {
        tys.extend(a.fields.iter().filter(|f| !f.weak).map(|f| f.ty));
        chain = match a.base.map(|b| cx.ty.kind(b)) {
            Some(TyKind::Adt(b, _)) => cx.adt(*b),
            _ => None,
        };
    }
    classes_in(cx, held_by, tys)
}

/// The classes the types `todo` name, through arrays, options, tuples, maps, structs, unions, type
/// arguments and what the values of an interface may be ([`Implementers`]); of a class named, its
/// live subclasses too. And whether an `any` or `unknown` is among them, or an object that keeps
/// one. A function value is named by its type. Not through a promise or a `shared` value.
fn classes_in(cx: &Ctx, held_by: &Implementers, mut todo: Vec<TyId>) -> (Vec<Node>, bool) {
    let (mut out, mut dynamic) = (vec![], false);
    let mut seen = FxHashSet::default();
    let mut parts = FxHashSet::default();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        // A record with named members is a brand of its record, which lowering sees.
        if let Some(base) = cx.brand_base(t) {
            todo.push(base);
            continue;
        }
        let kind = cx.ty.kind(t);
        match kind {
            TyKind::Dyn(i, _) => {
                match cx.dynamic(t) {
                    Some(_) => dynamic = true,
                    None => todo.extend(held_by.0.get(i).into_iter().flatten()),
                }
                continue;
            }
            TyKind::FnPtr { .. } => {
                out.push(Node::Fn(t));
                continue;
            }
            TyKind::Closure(d) => {
                out.push(Node::Closure(*d));
                continue;
            }
            TyKind::Promise(..) | TyKind::Shared(_) => continue,
            TyKind::Adt(c, _) if parts.insert(*c) => match cx.adt(*c) {
                Some(b) if b.kind == AdtKind::Class => with_subclasses(cx, *c, &mut out),
                Some(b) => {
                    dynamic |= keeps_source(cx, *c);
                    todo.extend(b.fields.iter().map(|f| f.ty));
                }
                None => {
                    let variants = cx.enum_info(*c).into_iter().flat_map(|e| &e.variants);
                    todo.extend(variants.flat_map(|v| v.payload.iter().copied()));
                }
            },
            _ => {}
        }
        todo.extend(crate::types::contents(kind));
    }
    (out, dynamic)
}

/// Adds to `out` the class `c` and the program's live subclasses of it, which a value of its type
/// may be. Not std's: an `Error` may be a `SuppressedError`, which holds two `any`s, in nearly every
/// program, and none of std's makes a cycle by itself.
fn with_subclasses(cx: &Ctx, c: DefId, out: &mut Vec<Node>) {
    let mut all = vec![c];
    let mut at = 0;
    while at < all.len() {
        let subclasses = cx.lazy.subclasses.get(&all[at]).into_iter().flatten();
        all.extend(subclasses.filter(|&&s| {
            cx.lazy.live.adts.contains(&s)
                && cx.adt(s).is_some_and(|a| !cx.modules[a.module].is_std)
        }));
        at += 1;
    }
    out.extend(all.into_iter().map(Node::Class));
}
