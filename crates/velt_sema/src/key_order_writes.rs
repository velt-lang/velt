//! The key order (`crate::key_order`) of objects that a write reaches by another way than their own
//! type.
//!
//! A write that isn't an assignment of the type's own field adds an absent optional field last
//! too: one through `any` (`u.p = 2`, `u[k] = v`, `Reflect.set` in a proxy's trap), through the
//! type of a cast, which may be a view of the object, and through an interface. An object type
//! with an optional field such a write may name carries its objects' own order (an
//! `OPTIONAL_WRITE` entry) where the write may reach one of them: held as a dynamic value
//! (`crate::element_flow::held_written`), or of a type that implements an interface. The order
//! costs a word in each object. Noted once every body is checked.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::element_flow::shape_of;
use crate::hir::{DefId, TyId, TyKind};
use crate::key_order::{may_carry_order_in, OPTIONAL_WRITE};
use crate::object_copies::Write;
use rustc_hash::{FxHashMap, FxHashSet};

/// Does `w` name an optional field of `d`? An empty name: a key known only at run time.
fn names(cx: &Ctx, d: DefId, w: &Write) -> bool {
    (cx.adt(d).into_iter().flat_map(|a| &a.fields))
        .any(|f| f.optional && (w.name.is_empty() || w.name == f.name))
}

/// The types of `types` with an optional field that one of `by` names.
fn written(cx: &Ctx, types: impl Iterator<Item = DefId>, by: &[&Write]) -> Vec<DefId> {
    let mut out: Vec<DefId> = types
        .filter(|&d| by.iter().any(|w| names(cx, d, w)) && may_carry_order_in(cx, d))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The writes through `any` or the type of a cast.
fn dynamic_writes<'a>(cx: &'a Ctx<'_>) -> Vec<&'a Write> {
    let targets = &cx.object_impls.views.targets;
    (cx.object_copies.writes.iter())
        .filter(|w| w.dynamic || w.ty.is_some_and(|t| targets.contains(&t)))
        .collect()
}

/// Notes the types whose objects carry their own order (module docs).
pub(crate) fn note_dynamic_writes(cx: &mut Ctx) {
    let found = dynamic_orders(cx);
    (cx.key_orders).extend(found.iter().map(|&d| (d, OPTIONAL_WRITE.to_vec())));
    cx.for_reload.dynamic_orders = found;
}

/// The types [`note_dynamic_writes`] notes.
pub(crate) fn dynamic_orders(cx: &mut Ctx) -> Vec<DefId> {
    // Of std's unit, the types of the modules the program loads (reading another decodes it).
    crate::body::lazy_std::prepare_walk(cx);
    let dynamic = dynamic_writes(cx);
    // Every type with such a field: the flow says which are held as a dynamic value, also within
    // another object or as what a function gives. It walks the program's bodies, so it is only
    // asked of those a type converted to `any` leads to.
    let mut held = match dynamic.is_empty() {
        true => vec![],
        false => {
            let types = crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT);
            written(cx, types.into_iter().map(|i| DefId(i as u32)), &dynamic)
        }
    };
    if !held.is_empty() {
        let converted = crate::any_iface_sites::held_types(cx);
        // Types of the same fields are one once compiled: an object of either is of both.
        let of = |d: &DefId| cx.adt(*d).map(shape_of);
        let within: FxHashSet<_> = (within_dynamic(cx, converted).iter())
            .filter_map(of)
            .collect();
        held.retain(|d| of(d).is_some_and(|s| within.contains(&s)));
    }
    let through_iface: Vec<&Write> = (cx.object_copies.writes.iter())
        .filter(|w| !w.dynamic && w.ty.is_none())
        .collect();
    let impls = cx.impls.iter().filter(|i| cx.has_impl(i));
    let implementing = impls.filter_map(|i| match *cx.ty.kind(i.ty) {
        TyKind::Adt(d, _) => Some(d),
        _ => None,
    });
    let mut found = written(cx, implementing, &through_iface);
    if !held.is_empty() {
        let by = crate::element_flow::held_written(cx, &held, &dynamic_writes(cx));
        found.extend(
            (held.iter().zip(by))
                .filter(|(&d, by)| by.iter().any(|w| names(cx, d, w)))
                .map(|(&d, _)| d),
        );
    }
    found
}

/// The types a value converted to `any` may hold, or give: the types converted, and from each
/// those of its parts, its fields, the results of its methods, the classes that extend it and
/// those that implement an interface. By definition, whatever the type arguments: these are
/// types on the way too.
fn within_dynamic(cx: &Ctx, converted: Vec<TyId>) -> FxHashSet<DefId> {
    let mut wider: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    for i in cx.impls.iter().filter(|i| cx.has_impl(i)) {
        wider.entry(i.iface).or_default().push(i.ty);
    }
    let mut subclasses: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        if let Some(TyKind::Adt(b, _)) = cx.adt(d).and_then(|a| a.base).map(|b| cx.ty.kind(b)) {
            subclasses.entry(*b).or_default().push(d);
        }
    }
    let mut todo = converted;
    let (mut types, mut out) = (FxHashSet::default(), FxHashSet::default());
    let mut defs: Vec<DefId> = vec![];
    while let Some(t) = todo.pop() {
        if !types.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t);
        todo.extend(crate::types::contents(kind));
        match *kind {
            TyKind::Adt(d, _) | TyKind::Closure(d) => defs.push(d),
            TyKind::Dyn(d, _) => {
                defs.push(d);
                todo.extend(wider.get(&d).into_iter().flatten());
            }
            _ => {}
        }
        while let Some(d) = defs.pop() {
            if !out.insert(d) {
                continue;
            }
            defs.extend(subclasses.get(&d).into_iter().flatten());
            match &cx.info[d.0 as usize] {
                DefInfo::Adt(a) => {
                    todo.extend(a.fields.iter().map(|f| f.ty));
                    let methods = a.methods.values().filter(|m| !m.is_static);
                    todo.extend(methods.map(|m| cx.fn_info(m.def).ret));
                }
                DefInfo::Iface(i) => {
                    todo.extend(i.fields.iter().map(|f| f.ty));
                    todo.extend(i.methods.iter().map(|m| m.ret));
                }
                DefInfo::Enum(e) => {
                    todo.extend(e.variants.iter().flat_map(|v| v.payload.iter().copied()));
                }
                DefInfo::Fn(f) => todo.push(f.ret),
                _ => {}
            }
        }
    }
    out
}
