//! What the fields of a live class demand (`live.rs` `live_types_of`): the weak core for a `weak`
//! one, the cycle collector where its objects may form a cycle that a collection can walk.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::Construct;

use super::constructs::{def_name, PROXY_CLASS};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// Notes the constructs that the fields of the live type `d` demand.
pub(super) fn note_class(cx: &mut Ctx, d: DefId) {
    let Some(a) = cx.adt(d) else {
        return;
    };
    let class = a.kind == AdtKind::Class;
    // A `weak` field's reads, writes and drop call the weak core's hooks (`weak_fields`).
    if a.fields.iter().any(|f| f.weak) {
        cx.lazy.live.present |= Construct::Weak.bit();
    }
    // The collector is for lowering alone and gives no diagnostic: a check nothing lowers
    // (`velt check`) neither loads its modules nor checks them.
    let wanted = class && cx.lazy.live.present & Construct::Cycles.bit() == 0;
    if wanted && crate::body::lazy_std::lowers(cx) && on_cycle(cx, d) {
        cx.lazy.live.present |= Construct::Cycles.bit();
    }
}

/// Does class `d` lead to a cycle of classes, whose objects lowering may track (velt_vir
/// `boxing/cycles_walked.rs`)? Its edges are the classes the types of a class's fields name
/// ([`held_classes`]). The walk is depth first over the classes no walk has finished, so all the
/// live classes together are walked once.
fn on_cycle(cx: &mut Ctx, d: DefId) -> bool {
    if cx.lazy.live.acyclic.contains(&d) {
        return false;
    }
    let mut open = FxHashSet::from_iter([d]);
    let mut stack = vec![(d, held_classes(cx, d))];
    while let Some((at, held)) = stack.last_mut() {
        let Some(c) = held.pop() else {
            let done = *at;
            stack.pop();
            open.remove(&done);
            cx.lazy.live.acyclic.insert(done);
            continue;
        };
        if cx.lazy.live.acyclic.contains(&c) {
            continue;
        }
        // The `Proxy` class holds its target as an `any`, which may be what holds the proxy, and an
        // object that keeps extra keys the object it was converted from.
        let hidden = keeps_source(cx, c) || def_name(cx, c).as_deref() == Some(PROXY_CLASS);
        if !open.insert(c) || hidden {
            return true;
        }
        let held = held_classes(cx, c);
        stack.push((c, held));
    }
    false
}

/// May an object of the object type `d` keep the object it was converted from (`extra_keys.rs`)?
/// A type parameter converted to stands for any object type.
fn keeps_source(cx: &Ctx, d: DefId) -> bool {
    let live = &cx.lazy.live;
    live.present & Construct::ExtraKeys.bit() != 0
        && cx.adt(d).is_some_and(|a| a.kind != AdtKind::Class)
        && (live.extra_targets.iter()).any(|&t| match cx.ty.kind(t) {
            TyKind::Adt(a, _) => *a == d,
            _ => true,
        })
}

/// Another type's objects may keep their source ([`keeps_source`]): the live classes are asked
/// again.
pub(super) fn note_sources(cx: &mut Ctx) {
    if cx.lazy.live.present & Construct::ExtraKeys.bit() == 0 {
        return;
    }
    cx.lazy.live.acyclic.clear();
    let live: Vec<DefId> = cx.lazy.live.adts.iter().copied().collect();
    for d in live {
        note_class(cx, d);
    }
}

/// The classes whose objects an object of class `d` may hold by a reference that a collection
/// follows, and the object types that keep one of their own ([`keeps_source`]): those the types of its fields name, through arrays, options, tuples, maps, structs,
/// unions and type arguments. Not through a function, interface or dynamic value, a promise or a
/// `shared` value, nor by a `weak` field. None for a class of a hierarchy, whose objects have a
/// table and are not tracked, nor for one std marks `@acyclic()`.
fn held_classes(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let mut out = vec![];
    let Some(a) = cx.adt(d) else {
        return out;
    };
    if a.base.is_some() || crate::decorators::acyclic::marked(cx, d) {
        return out;
    }
    let mut seen = FxHashSet::default();
    let mut parts = FxHashSet::default();
    let mut todo: Vec<TyId> = a.fields.iter().filter(|f| !f.weak).map(|f| f.ty).collect();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t);
        match kind {
            TyKind::FnPtr { .. }
            | TyKind::Closure(_)
            | TyKind::Dyn(..)
            | TyKind::Promise(..)
            | TyKind::Shared(_) => continue,
            TyKind::Adt(c, _) if parts.insert(*c) => match cx.adt(*c) {
                Some(b) if b.kind == AdtKind::Class => out.push(*c),
                Some(_) if keeps_source(cx, *c) => out.push(*c),
                Some(b) => todo.extend(b.fields.iter().map(|f| f.ty)),
                None => {
                    let variants = cx.enum_info(*c).into_iter().flat_map(|e| &e.variants);
                    todo.extend(variants.flat_map(|v| v.payload.iter().copied()));
                }
            },
            _ => {}
        }
        todo.extend(crate::types::contents(kind));
    }
    out
}
