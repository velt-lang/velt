//! The object types whose objects keep the keys their type lacks (#5360,
//! `hir::Program::extra_keys`): Node's object keeps every key it was given, and a Velt object
//! type has the fields it declares, so an object a conversion from `any` builds (`v as T`, a
//! typed parameter given an `any`, the `{} as D` record's) keeps the source's other keys in a
//! hidden field of its own (velt_vir `extra_keys.rs`, std/lang/hooks/extra_keys.velt). The types
//! are those the program's conversions target, a generic one's as each site instantiating it
//! makes it, and the object types of their fields, which the same conversion fills (to the depth
//! a fill goes, velt_vir `any_record::FILL_DEPTH`). A program with none has the slot nowhere.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::{Construct, ConstructSet};

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind, TyOp};

/// How deep the fields of a target are followed: velt_vir's `FILL_DEPTH`.
const FILL_DEPTH: u32 = 4;

/// What a non-std definition's conversions of an `any` (`AnyTo` targets) demand:
/// `Construct::ExtraKeys` where one may build an object whose type keeps extra keys.
pub(crate) fn constructs(cx: &Ctx, conversions: &[TyId]) -> ConstructSet {
    match conversions.iter().any(|&t| may_keep(cx, t)) {
        true => Construct::ExtraKeys.bit(),
        false => 0,
    }
}

/// May a conversion of an `any` to `t` build an object whose type keeps extra keys: an object
/// type, a type known per instantiation, or one holding either (an option, an array, a union)?
pub(crate) fn may_keep(cx: &Ctx, t: TyId) -> bool {
    let mut seen = FxHashSet::default();
    may_keep_in(cx, t, &mut seen)
}

fn may_keep_in(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) || seen.len() > 256 {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Param(_) | TyKind::Op(TyOp::Intersect, _) => true,
        TyKind::Adt(d, _) if keeps(cx, d) => true,
        TyKind::Adt(d, _) => (cx.enum_info(d).into_iter())
            .flat_map(|e| e.variants.iter().flat_map(|v| v.payload.iter().copied()))
            .collect::<Vec<_>>()
            .into_iter()
            .any(|p| may_keep_in(cx, p, seen)),
        TyKind::Array(e) | TyKind::Option(e, _) => may_keep_in(cx, e, seen),
        _ => false,
    }
}

/// The types an `any` converted to `t` (an option, an array, a union) may build: its payloads,
/// elements and members, with `t`'s arguments.
fn members(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    match cx.ty.kind(t).clone() {
        TyKind::Array(e) | TyKind::Option(e, _) => vec![e],
        TyKind::Adt(d, args) => {
            let payloads: Vec<TyId> = (cx.enum_info(d).into_iter())
                .flat_map(|e| e.variants.iter().flat_map(|v| v.payload.iter().copied()))
                .collect();
            payloads
                .into_iter()
                .map(|p| match args.is_empty() {
                    true => p,
                    false => cx.subst(p, &args),
                })
                .collect()
        }
        _ => vec![],
    }
}

/// Is `d` an object type of the program's (an anonymous one, a field-only interface's, a
/// `struct`), not a class, whose objects can keep extra keys?
fn keeps(cx: &Ctx, d: DefId) -> bool {
    let Some(a) = cx.adt(d) else {
        return false;
    };
    let object =
        a.kind == AdtKind::Anon || a.kind == AdtKind::Struct || cx.field_only_of.contains_key(&d);
    object
        && !a.fields.is_empty()
        && !crate::any_iface_sites::std_def(cx, d)
        && !(a.fields.iter()).any(|f| f.name.starts_with('#'))
}

/// The object types whose objects keep the keys their type lacks (module docs), sorted. Nothing
/// in a program whose own code converts no `any` to an object type.
pub(crate) fn program_types(
    cx: &mut Ctx,
    demanded: &velt_common::hook_demand::HookSet,
) -> Vec<DefId> {
    let fill = velt_common::std_hooks::hook_index::extra_fill;
    if !demanded.contains(fill) || cx.any.is_none() {
        return vec![];
    }
    let mut keep = |cx: &mut Ctx, t: TyId| may_keep(cx, t);
    let targets = crate::any_iface_sites::conversion_targets(cx, &mut keep);
    let mut out: Vec<DefId> = vec![];
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut todo: Vec<(TyId, u32)> = targets.into_iter().map(|t| (t, 0)).collect();
    while let Some((t, depth)) = todo.pop() {
        if depth > FILL_DEPTH || !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) if keeps(cx, d) => {
                if !out.contains(&d) {
                    out.push(d);
                }
                let fields: Vec<TyId> = (cx.adt(d).into_iter())
                    .flat_map(|a| a.fields.iter().map(|f| f.ty))
                    .collect();
                for f in fields {
                    let f = match args.is_empty() {
                        true => f,
                        false => cx.subst(f, &args),
                    };
                    todo.push((f, depth + 1));
                }
            }
            _ => {
                let parts = members(cx, t);
                todo.extend(parts.into_iter().map(|c| (c, depth)));
            }
        }
    }
    out.sort_unstable();
    out
}
