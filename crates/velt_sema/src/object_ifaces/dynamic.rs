//! The implementations made for the conversions through `any` of the whole program
//! ([`make_dynamic_object_impls`], module docs of `object_ifaces`), once every body is checked.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::literal_ifaces_via_any::LiteralImpls;

/// Once every body is checked: the implementation of each interface a dynamic value is
/// converted to for each object type converted to `any` that fits (module docs).
pub(crate) fn make_dynamic_object_impls(cx: &mut Ctx) {
    // A target written with type parameters is each one it becomes at the sites instantiating
    // its definition (`view<number>` converts to `Box<number>`), as lowering converts there.
    let generic = std::mem::take(&mut cx.object_impls.generic_targets);
    cx.note_generic_sources(!(generic.is_empty() && cx.object_impls.targets.is_empty()));
    // The bodies of a unit convert the objects of the programs too, which aren't known yet: each
    // program makes the implementations for its own, from the targets the unit keeps.
    let for_programs = (cx.makes_unit()).then(|| generic.clone());
    let params = generic
        .iter()
        .any(|t| matches!(cx.ty.kind(*t), TyKind::Param(_)));
    cx.object_impls.param_fillable = params && cx.some_iface_fillable();
    if (generic.into_iter()).any(|t| cx.may_fill_generic(t)) {
        for t in crate::any_iface_sites::instantiated_conversions(cx) {
            cx.note_dyn_object_target(t);
        }
    }
    // The implementations made convert values themselves: a method whose function returns an
    // `any` converts its result to the interface's result type (`mk(): L3` filled by
    // `mk() { return inner(); }`), a new target, and an object literal they hold may be a new
    // source. Each pair is made once, until no new ones appear (#1952). A target whose type
    // arguments grew without end (`next(): N<T[]>` in `N<T>` makes `N<number[]>`, then
    // `N<number[][]>`, ...) is not made, as such a source is not (`note_dyn_object_source`):
    // converting to it stays a `TypeError`.
    let mut targets: Vec<(DefId, Vec<TyId>)> = vec![];
    let mut done: FxHashSet<(TyId, DefId, Vec<TyId>)> = FxHashSet::default();
    let mut literals = LiteralImpls::default();
    let mut scanned = 0;
    loop {
        // Before the implementations of the extensions are made: their objects' new fields.
        cx.widen_converted();
        // The object types made as an interface some value of is cast to an extension, including
        // those whose implementations the last round made.
        if !cx.object_impls.downcast_from.is_empty() {
            let from: Vec<TyId> = (cx.impls[scanned..].iter())
                .filter(|i| i.generics == 0 && cx.object_impls.downcast_from.contains(&i.iface))
                .map(|i| i.ty)
                .collect();
            scanned = cx.impls.len();
            for t in from {
                if cx.is_object_type(t) {
                    cx.note_dyn_object_source(t);
                } else if cx.widened_literal_struct(t) && !cx.object_impls.sources.contains(&t) {
                    cx.object_impls.sources.push(t);
                }
            }
        }
        for t in std::mem::take(&mut cx.object_impls.targets) {
            if !targets.contains(&t) && !cx.ty.args_too_deep(&t.1) {
                targets.push(t);
            }
        }
        let sources = cx.object_impls.sources.clone();
        let mut made_any = false;
        // The interfaces cast to an extension adding fields first: the object types implementing
        // them are widened before their implementations of the extensions are made.
        let widened_from = cx.widened_ifaces();
        let (first, rest): (Vec<_>, Vec<_>) =
            (targets.iter().cloned()).partition(|(i, _)| widened_from.contains(i));
        for (k, pass) in [first, rest].into_iter().enumerate() {
            if k == 1 && !widened_from.is_empty() {
                cx.widen_converted();
            }
            for &t in &sources {
                velt_common::give_up::point();
                for (iface, args) in pass.iter().cloned() {
                    if done.insert((t, iface, args.clone())) {
                        made_any = true;
                        dynamic_object_impl(cx, &mut literals, t, iface, &args);
                    }
                }
            }
        }
        if !made_any {
            break;
        }
    }
    if let Some(generic) = for_programs {
        cx.object_impls.targets = targets;
        cx.object_impls.generic_targets = generic;
    }
}

/// The implementation of `iface<args>` for the object type (or literal interface value) `t`
/// held by an `any`, when it fits ([`make_dynamic_object_impls`]).
fn dynamic_object_impl(
    cx: &mut Ctx,
    literals: &mut LiteralImpls,
    t: TyId,
    iface: DefId,
    args: &[TyId],
) {
    match cx.ty.kind(t).clone() {
        TyKind::Dyn(have, from) => {
            if have != iface && cx.iface_upcast((have, &from), (iface, args)) {
                cx.generic_called.upcasts.insert((have, iface));
            } else if have != iface {
                cx.literal_iface_via_any(literals, have, iface, args);
            }
        }
        _ => {
            if cx.object_iface_impl(t, iface, args).is_none() {
                cx.object_iface_impl_of(t, iface, args, true);
            }
        }
    }
}
