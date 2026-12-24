//! What tells `record_hooks_needed` that the program converts an `any` to a record with string
//! keys.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// What one definition of a non-std module tells `record_hooks_needed`: the types in its
/// code, the type arguments it gives, its `AnyTo` targets and the `(value, any)` types of its
/// `ToDyn`s.
pub(super) fn note_user_conversions(
    cx: &mut Ctx,
    types: &[TyId],
    (targs, asked): (&[TyId], &mut FxHashSet<TyId>),
    to: &[TyId],
    into: &[(TyId, TyId)],
) {
    if !cx.lazy.user_record {
        cx.lazy.user_record = gives_record(cx, types, targs, asked);
    }
    let held: Vec<TyId> = (into.iter())
        .filter(|(_, d)| cx.dynamic(*d).is_some())
        .map(|(v, _)| *v)
        .collect();
    if !cx.lazy.generic_any {
        cx.lazy.generic_any = to.iter().chain(&held).any(|&t| cx.ty.mentions_param(t));
    }
    if !cx.lazy.record_conversion {
        // An `any` converted to a record with string keys (a copy, or a view of the object:
        // velt_vir record_view.rs) needs the hooks too.
        let mut seen = FxHashSet::default();
        cx.lazy.record_conversion = held.iter().any(|&t| holds_record_inside(cx, t))
            || (held.iter()).any(|&t| method_takes_record(cx, t, &mut seen))
            || to
                .iter()
                .any(|&t| matches!(record_args(cx, t), Some((k, _)) if k == cx.ty.str_));
    }
}

/// May a type parameter of the program's own code be a type holding a record with string keys:
/// does this code give one as a type argument (`targs`), or have a value of a class that extends
/// one given it (`class Rows extends Table<Record<string, number>>`)? Only the program's own code
/// gives its generic functions and classes their types. `asked`: the types found to be none.
fn gives_record(cx: &mut Ctx, types: &[TyId], targs: &[TyId], asked: &mut FxHashSet<TyId>) -> bool {
    let mut holds = |cx: &mut Ctx, t: TyId| {
        holds_string_record_once(cx, t) || method_takes_record(cx, t, asked)
    };
    if targs.iter().any(|&t| holds(cx, t)) {
        return true;
    }
    for &t in types {
        let mut class = cx.class_of(t).map(|(d, _)| d);
        while let Some(d) = class {
            let Some(a) = cx.adt(d).filter(|a| !cx.modules[a.module].is_std) else {
                break;
            };
            let base = a.base;
            let given = base.map(|b| crate::types::children(cx.ty.kind(b)));
            if given.into_iter().flatten().any(|g| holds(cx, g)) {
                return true;
            }
            class = base.and_then(|b| cx.class_of(b)).map(|(d, _)| d);
        }
    }
    false
}

/// Does a value of type `t` held in an `any` have a member, element or value of a type holding a
/// record with string keys, which a write through the `any` converts to? (A record of numbers
/// put into an `any` does not.)
fn holds_record_inside(cx: &Ctx, t: TyId) -> bool {
    let mut seen = FxHashSet::default();
    match record_args(cx, t) {
        Some((k, v)) if k == cx.ty.str_ => holds_string_record(cx, v, &mut seen),
        _ => holds_string_record(cx, t, &mut seen),
    }
}

/// Does a method of a class of the program's take a record with string keys, where a value of type
/// `t` held in an `any` is, or holds, an instance of it: a call of the method through the `any`
/// converts its argument to one? An instance is one of a subclass too, and of any class
/// implementing an interface of the program's.
fn method_takes_record(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    let (mut types, mut classes) = (vec![t], vec![]);
    let mut seen_classes = FxHashSet::default();
    loop {
        if let Some(d) = classes.pop() {
            let Some(a) = cx.adt(d).filter(|_| seen_classes.insert(d)) else {
                continue;
            };
            if cx.modules[a.module].is_std {
                continue;
            }
            if a.kind == AdtKind::Class && a.methods.values().any(|m| takes_record(cx, m.def)) {
                return true;
            }
            types.extend(a.fields.iter().map(|f| f.ty).chain(a.base));
            classes.extend(cx.lazy.subclasses.get(&d).into_iter().flatten());
            continue;
        }
        let Some(t) = types.pop() else {
            return false;
        };
        if !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t);
        types.extend(crate::types::contents(kind));
        match kind {
            TyKind::Adt(d, _) => {
                classes.push(*d);
                let variants = cx.enum_info(*d).into_iter().flat_map(|e| &e.variants);
                types.extend(variants.flat_map(|v| v.payload.iter().copied()));
            }
            TyKind::Dyn(d, _)
                if cx.dynamic(t).is_none()
                    && cx.iface(*d).is_some_and(|i| !cx.modules[i.module].is_std) =>
            {
                types.extend(cx.impls.iter().filter(|i| i.iface == *d).map(|i| i.ty));
            }
            _ => {}
        }
    }
}

/// Does function `d` have a parameter of a type holding a record with string keys?
fn takes_record(cx: &Ctx, d: DefId) -> bool {
    let mut seen = FxHashSet::default();
    (cx.fn_info(d).params.iter()).any(|p| holds_string_record(cx, p.ty, &mut seen))
}

/// The key and value types of record type `t`, also of one with named members next to its index
/// signature (`{ a?: X } & Record<string, unknown>`), which is that record once lowered.
pub(crate) fn record_args(cx: &Ctx, t: TyId) -> Option<(TyId, TyId)> {
    let t = cx.record_view(t).map_or(t, |(base, _)| base);
    cx.record_type_args(t)
}

/// [`holds_string_record`] of `t`, keeping the types a "no" looked at: none of them holds one
/// either, and the walk asks again about the same types for every definition that has them.
pub(super) fn holds_string_record_once(cx: &mut Ctx, t: TyId) -> bool {
    let mut seen = FxHashSet::default();
    let holds = holds_string_record(cx, t, &mut seen);
    if !holds {
        cx.lazy.no_string_record.extend(seen);
    }
    holds
}

/// Does `t` hold a record with string keys: itself, a part of it, a field of a class or struct
/// or a member of a union in it (the type an `any` converts to)?
pub(super) fn holds_string_record(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if cx.lazy.no_string_record.contains(&t) || !seen.insert(t) {
        return false;
    }
    if record_args(cx, t).is_some_and(|(k, _)| k == cx.ty.str_) {
        return true;
    }
    let kind = cx.ty.kind(t).clone();
    if let TyKind::Adt(d, _) = kind {
        let fields: Vec<TyId> = cx
            .adt(d)
            .map(|a| a.fields.iter().map(|f| f.ty).collect())
            .unwrap_or_default();
        if fields.into_iter().any(|f| holds_string_record(cx, f, seen)) {
            return true;
        }
        // A union's members (`X | Record<string, string>`), as declared: a generic one's
        // `Record<string, T>` still has string keys.
        let members: Vec<TyId> = (cx.enum_info(d).iter())
            .flat_map(|e| e.variants.iter().flat_map(|v| v.payload.iter().copied()))
            .collect();
        if members
            .into_iter()
            .any(|m| holds_string_record(cx, m, seen))
        {
            return true;
        }
    }
    (crate::types::contents(&kind).into_iter()).any(|c| holds_string_record(cx, c, seen))
}
