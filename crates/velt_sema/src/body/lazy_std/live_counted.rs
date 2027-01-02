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
    /// An object type: the type, where its type arguments are known.
    Object(DefId, Option<TyId>),
    /// A captured variable of this type that closures share: it may come to hold one of them.
    Cell(TyId),
    /// An array, or a class at its type arguments (a `Map<string, F>`): what holds its elements.
    Of(TyId),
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

/// Notes the types that `d` captures, if it is a closure, each with whether the variable may get its value
/// later (`Capture::late`).
pub(super) fn note_captures(cx: &mut Ctx, d: DefId) {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return;
    };
    let locals = (f.captures.iter()).map(|c| (&f.body.locals[c.inner.0 as usize], c.late));
    let held = locals
        .filter(|(l, _)| !l.weak)
        .map(|(l, late)| (l.ty, late));
    let held: Vec<(TyId, bool)> = held.collect();
    let live = &mut cx.lazy.live;
    let was = match held.is_empty() {
        true => live.captured.remove(&d),
        false => live.captured.insert(d, held),
    };
    // Checked again (a kept check's reload), it may capture others, which are as many.
    if was.is_some_and(|was| live.captured.get(&d) != Some(&was)) {
        live.cycles_asked = Asked::default();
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

/// Notes the cycle collector where a live class or object type is on a cycle, whose objects lowering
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
/// that keeps one ([`keeps_source`])? By its type arguments too, as a `Map<string, unknown>` does.
/// Not an array that no class or object is on the way to: no collection starts from those.
fn through_dynamic(cx: &Ctx, held_by: &Implementers) -> bool {
    let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
    let Held {
        nodes: mut todo,
        of_class,
        ..
    } = classes_in(cx, held_by, held);
    if of_class {
        return true;
    }
    let mut met = FxHashSet::default();
    while let Some(d) = todo.pop() {
        if !met.insert(d) {
            continue;
        }
        let more = held_by_node(cx, held_by, d);
        if more.dynamic {
            return true;
        }
        todo.extend(more.nodes);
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

/// Is `d` an object type that isn't std's own? Lowering tracks no objects of those (velt_vir
/// `boxing/cycles_walked.rs`).
fn own_object(cx: &Ctx, d: DefId) -> bool {
    (cx.adt(d)).is_some_and(|a| a.kind != AdtKind::Class && !cx.modules[a.module].is_std)
}

/// What values may be that their type doesn't say.
struct Implementers {
    /// The program's live types that implement each interface, and the closures that are values of each
    /// generic function type: what a value of it may hold. Not
    /// std's own: nearly every program has iterators that hold iterators, which make no cycle by
    /// themselves.
    of: FxHashMap<DefId, Vec<TyId>>,
    /// The function types that methods called through an `any` take. Such a call gives the method a
    /// closure that holds the function it was given as an `any`; it is made once the bodies are
    /// checked (`any_impls`), too late to ask for the collector without checking again.
    from_any: Vec<Shape>,
}

impl Implementers {
    fn new(cx: &Ctx) -> Implementers {
        let mut of: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
        for imp in &cx.impls {
            let d = match cx.ty.kind(imp.ty) {
                TyKind::Adt(d, _) => d,
                // A value of a generic function type is one of its closures.
                TyKind::Closure(d) if cx.lazy.live.captured.contains_key(d) => {
                    of.entry(imp.iface).or_default().push(imp.ty);
                    continue;
                }
                _ => continue,
            };
            let own = cx.adt(*d).is_some_and(|a| !cx.modules[a.module].is_std);
            if own && cx.lazy.live.adts.contains(d) {
                of.entry(imp.iface).or_default().push(imp.ty);
            }
        }
        let from_any = callbacks_of_any(cx);
        Implementers { of, from_any }
    }
}

/// Is a live class, an array or an object type that isn't std's own, on a cycle of what objects and closures hold
/// ([`held_by_node`])? Or a variable that closures share: a cycle of closures alone is none.
fn on_cycle(cx: &Ctx, held_by: &Implementers) -> bool {
    let live = &cx.lazy.live;
    let mut nodes: Vec<Node> = (live.adts.iter())
        .filter_map(|&d| match is_class(cx, d) {
            true => Some(Node::Class(d)),
            false => own_object(cx, d).then_some(Node::Object(d, None)),
        })
        .chain(live.captured.keys().map(|&d| Node::Closure(d)))
        .collect();
    let mut at: FxHashMap<Node, u32> = nodes.iter().copied().zip(0..).collect();
    let mut edges: Vec<Vec<u32>> = vec![];
    while let Some(&n) = nodes.get(edges.len()) {
        let mut to = vec![];
        for c in held_by_node(cx, held_by, n).nodes {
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
        let starts = match n {
            Node::Class(_) => true,
            Node::Object(d, _) => own_object(cx, *d),
            Node::Of(_) | Node::Cell(_) => true,
            Node::Fn(_) | Node::Closure(_) => false,
        };
        starts && (size[of[i as usize] as usize] > 1 || to.contains(&i))
    })
}

/// The function types that the methods of the program's classes held as `any` take, of those methods
/// whose name the program calls on an `any`.
fn callbacks_of_any(cx: &Ctx) -> Vec<Shape> {
    if !cx.any.as_ref().is_some_and(|a| a.members) {
        return vec![];
    }
    let facts = &cx.method_facts;
    let mut out = vec![];
    for &t in &cx.lazy.dyn_held {
        let TyKind::Adt(d, _) = cx.ty.kind(t) else {
            continue;
        };
        let mut class = cx.adt(*d);
        while let Some(a) = class.filter(|a| !cx.modules[a.module].is_std) {
            let called = |key: &String| facts.computed_glue || facts.glue_keys.contains(key);
            let methods = a.methods.iter().filter(|(key, _)| called(key));
            for m in methods.filter_map(|(_, m)| cx.try_fn(m.def)) {
                for p in &m.params {
                    // One that may be left out, or be null, too.
                    let given = cx.ty.opt_payload(p.ty).unwrap_or(p.ty);
                    if let TyKind::FnPtr {
                        params, ret, rest, ..
                    } = cx.ty.kind(given)
                    {
                        out.push(Shape::of(cx, params, *ret, *rest));
                    }
                }
            }
            class = match a.base.map(|b| cx.ty.kind(b)) {
                Some(TyKind::Adt(b, _)) => cx.adt(*b),
                _ => None,
            };
        }
    }
    out
}

/// What values of some types hold by references that a collection follows ([`classes_in`]).
#[derive(Default)]
struct Held {
    nodes: Vec<Node>,
    /// A dynamic value is among it.
    dynamic: bool,
    /// One is, as a type argument of a class: a `Map<string, unknown>`, which is what a record is.
    of_class: bool,
}

/// What `n` holds by a reference that a collection follows: a class's objects ([`held_classes`]), or
/// what closures capture.
fn held_by_node(cx: &Ctx, held_by: &Implementers, n: Node) -> Held {
    let captured = &cx.lazy.live.captured;
    match n {
        Node::Class(d) => held_classes(cx, held_by, d),
        Node::Cell(t) => classes_in(cx, held_by, vec![t]),
        Node::Of(t) => {
            let kind = cx.ty.kind(t);
            let mut held = classes_in(cx, held_by, crate::types::contents(kind));
            if let TyKind::Adt(d, _) = kind {
                held.nodes.push(Node::Class(*d));
            }
            // What a dynamic element leads to is asked of the class that holds the array, as before.
            held.dynamic = false;
            held
        }
        Node::Object(d, t) => {
            let fields = cx.adt(d).into_iter().flat_map(|a| &a.fields);
            let fields = fields.filter(|f| !f.weak).map(|f| f.ty);
            let args = t.map(|t| crate::types::contents(cx.ty.kind(t)));
            let mut held = classes_in(
                cx,
                held_by,
                fields.chain(args.into_iter().flatten()).collect(),
            );
            held.dynamic |= keeps_source(cx, d);
            held
        }
        Node::Closure(d) => {
            let held = captured.get(&d).cloned().unwrap_or_default();
            captured_by(cx, held_by, held)
        }
        Node::Fn(t) => {
            let TyKind::FnPtr {
                params, ret, rest, ..
            } = cx.ty.kind(t)
            else {
                return Held::default();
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
            let mut held = captured_by(cx, held_by, held);
            held.dynamic |= held_by.from_any.iter().any(|s| s.fits(&of));
            held
        }
    }
}

/// What closures that capture variables of the types `held` hold: a variable that gets its value later by
/// a node of its own, which a cycle may go through alone.
fn captured_by(cx: &Ctx, held_by: &Implementers, held: Vec<(TyId, bool)>) -> Held {
    let cells: Vec<Node> = (held.iter().filter(|h| h.1))
        .map(|h| Node::Cell(h.0))
        .collect();
    let mut out = classes_in(cx, held_by, held.into_iter().map(|h| h.0).collect());
    out.nodes.extend(cells);
    out
}

/// The classes whose objects an object of exactly the class `d` may hold by a reference that a
/// collection follows: those the types of its fields and of its base classes' name
/// ([`classes_in`]), but for a `weak` field's. None for a class std marks `@acyclic()`, nor for what
/// holds an error's `cause` in a program that gives none: every error class has that field, and its
/// `unknown` may hold any object.
fn held_classes(cx: &Ctx, held_by: &Implementers, d: DefId) -> Held {
    if crate::decorators::acyclic::marked(cx, d)
        || crate::names_cause::holds_no_written_cause(cx, d)
    {
        return Held::default();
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
fn classes_in(cx: &Ctx, held_by: &Implementers, todo: Vec<TyId>) -> Held {
    let mut out = Held::default();
    // Each with whether it is a type argument of a class, or part of one.
    let mut todo: Vec<(TyId, bool)> = todo.into_iter().map(|t| (t, false)).collect();
    let mut seen = FxHashSet::default();
    let mut parts = FxHashSet::default();
    while let Some((t, mut of_class)) = todo.pop() {
        if !seen.insert((t, of_class)) {
            continue;
        }
        // A record with named members is a brand of its record, which lowering sees.
        if let Some(base) = cx.brand_base(t) {
            todo.push((base, of_class));
            continue;
        }
        let mut dynamic = false;
        let mut more: Vec<TyId> = vec![];
        let kind = cx.ty.kind(t);
        match kind {
            TyKind::Dyn(i, _) => match cx.dynamic(t) {
                Some(_) => dynamic = true,
                None => more.extend(held_by.of.get(i).into_iter().flatten()),
            },
            TyKind::FnPtr { .. } => out.nodes.push(Node::Fn(t)),
            TyKind::Closure(d) => out.nodes.push(Node::Closure(*d)),
            TyKind::Promise(..) | TyKind::Shared(_) => {}
            TyKind::Adt(c, _) => {
                let info = cx.adt(*c);
                let class = info.is_some_and(|a| a.kind == AdtKind::Class);
                match info {
                    _ if !parts.insert((*c, of_class)) => {}
                    Some(_) if class => with_subclasses(cx, *c, &mut out.nodes),
                    Some(b) => {
                        out.nodes.push(Node::Object(*c, Some(t)));
                        dynamic = keeps_source(cx, *c);
                        more.extend(b.fields.iter().map(|f| f.ty));
                    }
                    None => {
                        let variants = cx.enum_info(*c).into_iter().flat_map(|e| &e.variants);
                        more.extend(variants.flat_map(|v| v.payload.iter().copied()));
                    }
                }
                todo.extend(more.drain(..).map(|t| (t, of_class)));
                of_class |= class;
                if class && !crate::types::contents(kind).is_empty() {
                    out.nodes.push(Node::Of(t));
                }
                more.extend(crate::types::contents(kind));
            }
            _ => {
                if matches!(kind, TyKind::Array(_)) {
                    out.nodes.push(Node::Of(t));
                }
                more.extend(crate::types::contents(kind));
            }
        }
        out.dynamic |= dynamic;
        out.of_class |= dynamic && of_class;
        todo.extend(more.into_iter().map(|t| (t, of_class)));
    }
    out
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
