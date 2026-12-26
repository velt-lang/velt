//! What the fields of a live class demand (`live.rs` `live_types_of`): the weak core for a `weak`
//! one, the cycle collector where its objects may form a cycle that a collection can walk.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::Construct;

use super::constructs::{def_name, PROXY_CLASS};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, Def, DefId, TyId, TyKind};

/// The node of the walk that stands for all closures' environments: a function value's type does
/// not say which closure it is.
const CLOSURES: DefId = DefId(u32::MAX);

/// Notes the types that `d` captures, if it is a closure.
pub(super) fn note_captures(cx: &mut Ctx, d: DefId) {
    if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
        let captured = f.captures.iter();
        let locals = captured.map(|c| &f.body.locals[c.inner.0 as usize]);
        let live = &mut cx.lazy.live;
        live.captured
            .extend(locals.filter(|l| !l.weak).map(|l| l.ty));
    }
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
        (live.extra_targets.len(), live.captured.len(), live.present),
    );
    if std::mem::replace(&mut cx.lazy.live.cycles_asked, now) == now {
        return;
    }
    let held_by = Implementers::new(cx);
    let mut done = FxHashSet::default();
    let classes = cx.lazy.live.adts.iter().copied();
    let found = classes
        .filter(|&d| is_class(cx, d))
        .any(|d| on_cycle(cx, &held_by, &mut done, d));
    if found || through_dynamic(cx, &held_by) {
        cx.lazy.live.present |= Construct::Cycles.bit();
    }
}

/// Does a cycle go through a dynamic value: one of the classes whose objects live code puts into an
/// `any`, or a class those lead to, holds an `any` itself, which may hold any of them, or an object
/// that keeps one ([`keeps_source`])?
fn through_dynamic(cx: &Ctx, held_by: &Implementers) -> bool {
    let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
    let (mut todo, _) = classes_in(cx, held_by, held);
    let mut met = FxHashSet::default();
    while let Some(d) = todo.pop() {
        if !met.insert(d) {
            continue;
        }
        let (more, dynamic) = held_classes(cx, held_by, d);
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

/// Does class `d` lead to a cycle of classes? Its edges are the classes the types of a class's
/// fields name ([`held_classes`]). The walk is depth first over the classes no walk has finished
/// (`done`), so all the live classes together are walked once.
fn on_cycle(cx: &Ctx, held_by: &Implementers, done: &mut FxHashSet<DefId>, d: DefId) -> bool {
    if done.contains(&d) {
        return false;
    }
    let mut open = FxHashSet::from_iter([d]);
    let mut stack = vec![(d, held_classes(cx, held_by, d).0)];
    while let Some((at, held)) = stack.last_mut() {
        let Some(c) = held.pop() else {
            let at = *at;
            stack.pop();
            open.remove(&at);
            done.insert(at);
            continue;
        };
        if done.contains(&c) {
            continue;
        }
        // The `Proxy` class holds its target as an `any`, which may be what holds the proxy.
        let hidden = c != CLOSURES && def_name(cx, c).as_deref() == Some(PROXY_CLASS);
        if !open.insert(c) || hidden {
            return true;
        }
        let (held, _) = held_classes(cx, held_by, c);
        stack.push((c, held));
    }
    false
}

/// The classes whose objects an object of exactly the class `d` may hold by a reference that a
/// collection follows: those the types of its fields and of its base classes' name
/// ([`classes_in`]), but for a `weak` field's, and whether one may hold a dynamic value. None for a
/// class std marks `@acyclic()`, nor for what holds an error's `cause` in a program that gives none:
/// every error class has that field, and its `unknown` may hold any object. A closure's are those of
/// what live closures capture, but for the closures among it.
fn held_classes(cx: &Ctx, held_by: &Implementers, d: DefId) -> (Vec<DefId>, bool) {
    if d == CLOSURES {
        let captured = cx.lazy.live.captured.iter().copied().collect();
        let (mut held, dynamic) = classes_in(cx, held_by, captured);
        held.retain(|&c| c != CLOSURES);
        return (held, dynamic);
    }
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
/// one. A function value is named by [`CLOSURES`]. Not through a promise or a `shared` value.
fn classes_in(cx: &Ctx, held_by: &Implementers, mut todo: Vec<TyId>) -> (Vec<DefId>, bool) {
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
            TyKind::FnPtr { .. } | TyKind::Closure(_) => {
                out.push(CLOSURES);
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
fn with_subclasses(cx: &Ctx, c: DefId, out: &mut Vec<DefId>) {
    let from = out.len();
    out.push(c);
    let mut at = from;
    while at < out.len() {
        let subclasses = cx.lazy.subclasses.get(&out[at]).into_iter().flatten();
        out.extend(subclasses.filter(|&&s| {
            cx.lazy.live.adts.contains(&s)
                && cx.adt(s).is_some_and(|a| !cx.modules[a.module].is_std)
        }));
        at += 1;
    }
}
