//! What tells `record_hooks_needed` that the program converts an `any` to a record with string
//! keys.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{Bound, DefInfo};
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
    let held: Vec<TyId> = (into.iter())
        .filter(|(_, d)| cx.dynamic(*d).is_some())
        .map(|(v, _)| *v)
        .collect();
    if !cx.lazy.user_record {
        cx.lazy.user_record = gives_record(cx, types, targs, asked);
    }
    if !cx.lazy.generic_any {
        cx.lazy.generic_any = to.iter().chain(&held).any(|&t| cx.ty.mentions_param(t));
    }
    if !cx.lazy.record_conversion {
        // An `any` converted to a record with string keys (a copy, or a view of the object:
        // velt_vir record_view.rs) needs the hooks too.
        cx.lazy.record_conversion = held.iter().any(|&t| holds_record_inside(cx, t, asked))
            || to
                .iter()
                .any(|&t| matches!(record_args(cx, t), Some((k, _)) if k == cx.ty.str_));
    }
}

/// May a use of a value of type `t` held in an `any` convert what it is given to a record with string
/// keys: a member or an element written, a method called, or the value itself, a function? Not asked
/// of a type parameter in it ([`params_reach_record`]). `asked`:
/// as for [`reaches_record`].
fn converts_to_record(cx: &mut Ctx, t: TyId, asked: &mut FxHashSet<TyId>) -> bool {
    matches!(cx.ty.kind(t), TyKind::Closure(d) if takes_record(cx, *d))
        || holds_record_inside(cx, t, asked)
}

/// What one definition of a non-std module tells [`params_reach_record`]: the types in its code and
/// the type arguments it gives (`Walk::given`).
pub(super) fn note_given(
    cx: &mut Ctx,
    types: &[TyId],
    given: &[(Option<DefId>, TyId)],
    asked: &mut FxHashSet<TyId>,
) {
    if cx.lazy.own_record {
        return;
    }
    let own = given_to_own(cx, given);
    cx.lazy.own_record = gives_record(cx, types, &own, asked);
}

/// Those of the type arguments `given` that the program's own generic functions and classes get.
pub(super) fn given_to_own(cx: &Ctx, given: &[(Option<DefId>, TyId)]) -> Vec<TyId> {
    let std = |cx: &Ctx, d: DefId| match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => cx.modules[f.module].is_std,
        DefInfo::Adt(a) => cx.modules[a.module].is_std,
        _ => false,
    };
    (given.iter())
        .filter(|(to, _)| to.is_none_or(|d| !std(cx, d)))
        .map(|&(_, t)| t)
        .collect()
}

/// Does the program's own code give one of its own generic functions or classes a type whose
/// values reach a record with string keys ([`gives_record`]), as far as the bodies checked say? A
/// type given to std's (`xs.map(…)`) converts nothing in the program's code. Yes where nothing
/// asked, as std isn't checked lazily and no unit's walk read the program.
fn params_reach_record(cx: &Ctx) -> bool {
    !(cx.lazy.on || cx.lazy.live.units) || cx.lazy.own_record
}

/// May a conversion the program's code makes give a view of an object as a record: one of a type
/// parameter's value (`generic`, [`params_reach_record`]), or of a value of one of the types `held`
/// to an `any` ([`converts_to_record`])? In a check by units the program's walk tells which classes
/// extend another and what the program gives its type parameters.
pub(crate) fn may_view_record(cx: &mut Ctx, generic: bool, held: Vec<TyId>) -> bool {
    if !generic && held.is_empty() {
        return false;
    }
    super::live::as_walked(cx, |cx| {
        let mut asked = FxHashSet::default();
        generic && params_reach_record(cx)
            || (held.into_iter()).any(|t| converts_to_record(cx, t, &mut asked))
    })
}

/// May a type parameter of the program's own code be a type whose values reach a record with
/// string keys ([`reaches_record`], [`gives`])?
fn gives_record(cx: &mut Ctx, types: &[TyId], targs: &[TyId], asked: &mut FxHashSet<TyId>) -> bool {
    gives(cx, types, targs, &mut |cx, t| reaches_record(cx, t, asked))
}

/// May a type parameter of the program's own code be a type that `is`: does this code give one as a
/// type argument (`targs`), or have a value of a class that extends one given it (`class Rows extends
/// Table<Record<string, number>>`), or of an interface given it, or of a class that implements one,
/// whose default methods run with it (#7134)? Only the program's own code gives its generic functions,
/// classes and interfaces their types.
pub(super) fn gives(
    cx: &mut Ctx,
    types: &[TyId],
    targs: &[TyId],
    is: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
) -> bool {
    if targs.iter().any(|&t| is(cx, t)) {
        return true;
    }
    for &t in types {
        if let TyKind::Dyn(d, args) = cx.ty.kind(t) {
            let bound = Bound {
                iface: *d,
                args: args.clone(),
            };
            if default_methods_given(cx, bound, is) {
                return true;
            }
        }
        let mut class = cx.class_of(t).map(|(d, _)| d);
        while let Some(d) = class {
            let Some(a) = cx.adt(d).filter(|a| !cx.modules[a.module].is_std) else {
                break;
            };
            let base = a.base;
            for b in a.implements.clone() {
                if default_methods_given(cx, b, is) {
                    return true;
                }
            }
            let given = base.map(|b| crate::types::children(cx.ty.kind(b)));
            if (given.into_iter().flatten()).any(|g| is(cx, g)) {
                return true;
            }
            class = base.and_then(|b| cx.class_of(b)).map(|(d, _)| d);
        }
    }
    false
}

/// Is a type parameter of the program's interface of `b` given a type that `is`, where the interface
/// has a method with a default body? (One that extends an interface given it has that one's default
/// methods with the type in them.)
fn default_methods_given(
    cx: &mut Ctx,
    b: Bound,
    is: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
) -> bool {
    let runs = cx.iface(b.iface).is_some_and(|i| {
        !cx.modules[i.module].is_std && i.methods.iter().any(|m| m.default.is_some())
    });
    runs && b.args.into_iter().any(|t| is(cx, t))
}

/// Does a value of type `t` held in an `any` reach a record with string keys, which a write or a
/// call through the `any` converts to? (A record of numbers put into an `any` does not.)
fn holds_record_inside(cx: &mut Ctx, t: TyId, asked: &mut FxHashSet<TyId>) -> bool {
    match record_args(cx, t) {
        Some((k, v)) if k == cx.ty.str_ => reaches_record(cx, v, asked),
        _ => reaches_record(cx, t, asked),
    }
}

/// Is a value of type `t` a record with string keys, or does it hold one, or an object with a method
/// of the program's that takes one? An object of a class may be of any class that extends it, one of
/// an interface of any class that implements it. `asked`: the types found to be none, in this walk of
/// the program's code.
fn reaches_record(cx: &mut Ctx, t: TyId, asked: &mut FxHashSet<TyId>) -> bool {
    let mut new = vec![];
    let reaches = find_record(cx, t, asked, &mut new);
    if reaches {
        // Not every type looked at is one that holds none.
        for t in new {
            asked.remove(&t);
        }
    }
    reaches
}

/// [`reaches_record`], with the types it adds to `asked` in `new`.
fn find_record(cx: &mut Ctx, t: TyId, asked: &mut FxHashSet<TyId>, new: &mut Vec<TyId>) -> bool {
    let (mut types, mut classes) = (vec![t], vec![]);
    let mut seen_classes = FxHashSet::default();
    loop {
        if let Some(d) = classes.pop() {
            let Some(a) = cx.adt(d).filter(|_| seen_classes.insert(d)) else {
                continue;
            };
            // What a std class declares was asked with its type.
            if !cx.modules[a.module].is_std {
                if a.kind == AdtKind::Class && a.methods.values().any(|m| takes_record(cx, m.def)) {
                    return true;
                }
                types.extend(a.fields.iter().map(|f| f.ty).chain(a.base));
            }
            classes.extend(cx.lazy.subclasses.get(&d).into_iter().flatten());
            continue;
        }
        let Some(t) = types.pop() else {
            return false;
        };
        if !asked.insert(t) {
            continue;
        }
        new.push(t);
        if holds_string_record_once(cx, t) {
            return true;
        }
        let kind = cx.ty.kind(t);
        types.extend(crate::types::contents(kind));
        match kind {
            TyKind::Adt(d, _) => {
                classes.push(*d);
                let variants = cx.enum_info(*d).into_iter().flat_map(|e| &e.variants);
                types.extend(variants.flat_map(|v| v.payload.iter().copied()));
            }
            TyKind::Dyn(d, _) if cx.dynamic(t).is_none() => {
                let mine = |t: TyId| {
                    let a = cx.class_of(t).and_then(|(d, _)| cx.adt(d));
                    a.is_none_or(|a| !cx.modules[a.module].is_std)
                };
                let all = cx.impls.iter().filter(|i| i.iface == *d);
                types.extend(all.map(|i| i.ty).filter(|&t| mine(t)));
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
pub(crate) fn holds_string_record_once(cx: &mut Ctx, t: TyId) -> bool {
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
