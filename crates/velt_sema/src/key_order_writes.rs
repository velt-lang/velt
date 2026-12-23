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
use crate::hir::{DefId, TyKind};
use crate::key_order::{may_carry_order_in, OPTIONAL_WRITE};
use crate::object_copies::Write;

/// Notes the types whose objects carry their own order (module docs).
pub(crate) fn note_dynamic_writes(cx: &mut Ctx) {
    let targets = &cx.object_impls.views.targets;
    let all = &cx.object_copies.writes;
    let dynamic: Vec<&Write> = (all.iter())
        .filter(|w| w.dynamic || w.ty.is_some_and(|t| targets.contains(&t)))
        .collect();
    let through_iface: Vec<&Write> = (all.iter())
        .filter(|w| !w.dynamic && w.ty.is_none())
        .collect();
    // An empty name: a key known only at run time.
    let names = |d: DefId, w: &Write| {
        (cx.adt(d).into_iter().flat_map(|a| &a.fields))
            .any(|f| f.optional && (w.name.is_empty() || w.name == f.name))
    };
    let written = |types: &mut dyn Iterator<Item = DefId>, by: &[&Write]| {
        let mut out: Vec<DefId> = types
            .filter(|&d| by.iter().any(|w| names(d, w)) && may_carry_order_in(cx, d))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    // Every type with such a field: the flow says which are held as a dynamic value, also within
    // another object or as what a function gives.
    let held = match dynamic.is_empty() {
        true => vec![],
        false => written(&mut (0..cx.info.len() as u32).map(DefId), &dynamic),
    };
    let mut implementing = cx.impls.iter().filter_map(|i| match *cx.ty.kind(i.ty) {
        TyKind::Adt(d, _) => Some(d),
        _ => None,
    });
    let mut found = written(&mut implementing, &through_iface);
    if !held.is_empty() {
        let by = crate::element_flow::held_written(cx, &held, &dynamic);
        found.extend(
            (held.iter().zip(by))
                .filter(|(&d, by)| by.iter().any(|w| names(d, w)))
                .map(|(&d, _)| d),
        );
    }
    let notes: Vec<_> = (found.into_iter())
        .map(|d| (d, OPTIONAL_WRITE.to_vec()))
        .collect();
    cx.key_orders.extend(notes);
}
