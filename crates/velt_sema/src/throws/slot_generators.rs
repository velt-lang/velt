//! Generators that share a vtable slot. Calling a generator throws nothing: what its body
//! throws is the `E` of the value it returns (`Generator<T, E>`), so generators are no members
//! of the dispatch groups (`groups`). But `next()`'s result is laid out by `E`, and a call
//! through the base class reads it as the base method's type has it, so an override's `E` has
//! to be the same (#5935).
//!
//! Where the types are written without errors, as in TypeScript, the generators of a slot share
//! one `E`, what any of them throws ([`share`]): each counts the others' errors beside its own.
//! An abstract method's `Generator<T>` takes the errors of what implements it, as such a type
//! takes those of any generator stored there (`generator_sites`). A generator whose `E` is
//! fixed, written or by an interface it implements, takes none, nor does one that overrides it
//! take any from below. What differs then is reported where the program reads an override's
//! result through a base class ([`check`]).
//!
//! An error type is said in the type parameters of the class whose method it is given to; one
//! that mentions a parameter that class hasn't is left out, and so differs.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Diagnostic;

use super::groups::Groups;
use super::infer::{own_final, srcs_final};
use super::slot_reads::read_as_base;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId};

/// The result `ret` of `over` to compare with `want`, that of `base`, which it overrides.
///
/// A generator's signature keeps its result with `E = never` and a written `E` as its `throws`
/// (`generator_sig`): against a method that is none it is the result as written, or, with no
/// error type written, whatever that method's says ([`share`], [`check`]).
pub(crate) fn compared_result(
    cx: &mut Ctx,
    (over, ret): (DefId, TyId),
    (base, want): (DefId, TyId),
) -> TyId {
    if !cx.fn_info(over).is_generator || cx.fn_info(base).is_generator {
        return ret;
    }
    let e = match cx.fn_info(over).declared_throws {
        Some(t) => t.ty,
        None => cx
            .generator_result_kind(want)
            .and_then(|(_, a, _)| a.get(1).copied()),
    };
    cx.with_generator_error(ret, e.unwrap_or(cx.ty.never))
}

/// Gives the generators that share a slot of the classes from `from` on each other's errors
/// (`Ctx::slot_errors`), once it is known which of them implement an interface method.
pub(crate) fn share(cx: &mut Ctx, from: u32) {
    let mut pairs = vec![];
    for i in from..cx.info.len() as u32 {
        let d = DefId(i);
        let Some(base) = cx.adt(d).and_then(|a| a.base).and_then(|b| cx.class_of(b)) else {
            continue;
        };
        let (own, inherited) = (cx.vtable_entries(d), cx.vtable_entries(base.0));
        for pair in inherited.into_iter().zip(own) {
            if let (Some(base), Some(over)) = pair {
                if over != base && generator(cx, over) {
                    pairs.push((base, over));
                }
            }
        }
    }
    if pairs.is_empty() {
        return;
    }
    let by_iface: FxHashSet<DefId> = cx.iface_generators.iter().map(|(d, _)| *d).collect();
    let bases: FxHashMap<DefId, DefId> = pairs.iter().map(|&(b, o)| (o, b)).collect();
    for (base, over) in pairs {
        if !by_iface.contains(&over) {
            let fixed = fixed(cx, base, &bases, &by_iface);
            share_pair(cx, base, over, fixed);
        }
    }
}

/// Are the errors of method `d` fixed, so that it takes none of its overrides' (`bases`: what
/// each one overrides)? By a written type, an interface it implements (`by_iface`), a finished
/// unit or a result that takes none (`Iterable<T>`); and so are those of what overrides a fixed
/// one: it has to agree with that one, and the first override that throws others is reported.
fn fixed(cx: &Ctx, d: DefId, bases: &FxHashMap<DefId, DefId>, by_iface: &FxHashSet<DefId>) -> bool {
    let mut at = d;
    // As many steps as there are overrides, should an error make the classes a cycle.
    for _ in 0..=bases.len() {
        let f = cx.fn_info(at);
        if f.declared_throws.is_some() || by_iface.contains(&at) || cx.is_frozen(at) {
            return true;
        }
        if !f.is_generator {
            return f.ret_span.and_then(|s| cx.site_in(s, f.ret)).is_none();
        }
        match bases.get(&at) {
            Some(&base) => at = base,
            None => return false,
        }
    }
    true
}

fn generator(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|f| f.is_generator)
}

/// [`share`] for generator `over` and the method `base` it overrides, whose errors are `fixed`
/// or not ([`fixed`]).
fn share_pair(cx: &mut Ctx, base: DefId, over: DefId, fixed: bool) {
    let Some(args) = base_args(cx, over, base) else {
        return;
    };
    let span = |cx: &Ctx, d: DefId| cx.fn_info(d).name_span;
    let written = |cx: &Ctx, d: DefId| cx.fn_info(d).declared_throws;
    let (over_span, base_span) = (span(cx, over), span(cx, base));
    let give = |cx: &mut Ctx, to: DefId, src: ThrowSrc| {
        cx.slot_errors.entry(to).or_default().push(src);
    };
    if written(cx, over).is_none() {
        // What `base` says or is written to throw, in the terms of `over`'s class.
        let says = match (generator(cx, base), written(cx, base)) {
            (true, None) => None,
            (true, Some(t)) => t.ty,
            (false, _) => {
                let ret = cx.fn_info(base).ret;
                let e = cx
                    .generator_result_kind(ret)
                    .and_then(|(_, a, _)| a.get(1).copied());
                cx.canon_error(e)
            }
        };
        if let Some(e) = says {
            let e = cx.subst(e, &args);
            give(cx, over, ThrowSrc::Direct(e, over_span));
        }
    }
    if !generator(cx, base) {
        return;
    }
    match written(cx, over) {
        Some(t) if !fixed => {
            if let Some(e) = t.ty.and_then(|e| in_base_terms(cx, over, e, &args)) {
                give(cx, base, ThrowSrc::Direct(e, base_span));
            }
        }
        Some(_) => {}
        None => {
            if written(cx, base).is_none() {
                give(cx, over, ThrowSrc::Call(base, args.clone(), over_span));
            }
            if !fixed {
                let back = params_back(cx, over, &args);
                give(cx, base, ThrowSrc::Call(over, back, base_span));
            }
        }
    }
}

/// The type arguments of the class of `base`, a method that `over` overrides, in the terms of
/// `over`'s class.
fn base_args(cx: &mut Ctx, over: DefId, base: DefId) -> Option<Vec<TyId>> {
    let (of, owner) = (cx.fn_info(over).owner?, cx.fn_info(base).owner?);
    let mut cur = cx.adt(of)?.base;
    while let Some((d, args)) = cur.and_then(|c| cx.class_of(c)) {
        if d == owner {
            return Some(args);
        }
        cur = cur.and_then(|c| cx.base_of(c));
    }
    None
}

/// The type parameters of `over`'s class in the terms of the class it extends at `args`:
/// `never` for one that class hasn't.
fn params_back(cx: &mut Ctx, over: DefId, args: &[TyId]) -> Vec<TyId> {
    let n = cx.fn_info(over).generics.len() as u32;
    (0..n)
        .map(|k| {
            let p = cx.ty.param(k);
            let at = args.iter().position(|a| *a == p);
            at.map_or(cx.ty.never, |i| cx.ty.param(i as u32))
        })
        .collect()
}

/// Error type `e` of `over` in the terms of the class it extends at `args`; `None` when it
/// can't be said there.
fn in_base_terms(cx: &mut Ctx, over: DefId, e: TyId, args: &[TyId]) -> Option<TyId> {
    let back = params_back(cx, over, args);
    let members = cx.error_members(e);
    if members.into_iter().any(|m| unsayable(cx, over, m, &back)) {
        return None;
    }
    let e = cx.subst(e, &back);
    cx.canon_error(Some(e))
}

/// Does error `m` of generator `g` mention a type parameter that has no type in `targs`
/// ([`params_back`])? No program calls a generator there: only [`share`] makes such sources.
pub(super) fn unsayable(cx: &Ctx, g: DefId, m: TyId, targs: &[TyId]) -> bool {
    if !targs.contains(&cx.ty.never) || !generator(cx, g) {
        return false;
    }
    let mut params = vec![];
    crate::types::collect_params(&cx.ty, m, &mut params);
    (params.iter()).any(|&k| targs.get(k as usize) == Some(&cx.ty.never))
}

/// Error type `t` of `g` without what can't be said at `targs` ([`unsayable`]).
pub(super) fn sayable(cx: &mut Ctx, g: DefId, t: Option<TyId>, targs: &[TyId]) -> Option<TyId> {
    let e = t?;
    let members = cx.error_members(e);
    if !members.iter().any(|&m| unsayable(cx, g, m, targs)) {
        return t;
    }
    let kept: Vec<TyId> = (members.into_iter())
        .filter(|&m| !unsayable(cx, g, m, targs))
        .collect();
    cx.error_union(&kept)
}

/// Reports each override of a slot whose generator throws other errors than the method it
/// overrides gives, where the program reads its result as that method's. `solved` writes the
/// solved error-set variables into an error type.
pub(super) fn check(
    cx: &mut Ctx,
    groups: &Groups,
    solved: impl Fn(&mut Ctx, Option<TyId>) -> Option<TyId>,
) {
    for &(slot, base, over) in &groups.overrides {
        if !generator(cx, base) && !generator(cx, over) {
            continue;
        }
        // Refused for its signature already (`collect::classes`).
        let at = cx.fn_info(over).name_span;
        let refused =
            |d: &Diagnostic| d.is_error() && d.labels.first().is_some_and(|l| l.span == at);
        if cx.diags.iter().any(refused) {
            continue;
        }
        let (Some(b), Some(o)) = (value_errors(cx, base), value_errors(cx, over)) else {
            continue;
        };
        let Some(args) = base_args(cx, over, base) else {
            continue;
        };
        let said = b.map(|t| cx.subst(t, &args));
        let said = cx.canon_error(said);
        let (b, o) = (solved(cx, said), solved(cx, o));
        if b == o || subclass(cx, (b, o)) || !read_as_base(cx, slot, over) {
            continue;
        }
        if !seed(cx, (base, b), (over, o), &args) {
            report(cx, (base, b), (over, o));
        }
    }
}

/// Is the override's error `o` a subclass of the base method's `b`? Both are one pointer in the
/// result, and what a caller does with the base class it may do with the subclass.
fn subclass(cx: &mut Ctx, (b, o): (Option<TyId>, Option<TyId>)) -> bool {
    let (Some(b), Some(o)) = (b, o) else {
        return false;
    };
    let mut cur = Some(o);
    while let Some(t) = cur.filter(|t| cx.class_of(*t).is_some()) {
        if t == b {
            return true;
        }
        cur = cx.base_of(t);
    }
    false
}

/// Method `base`, no generator, gives a `Generator<T>` written without an error type: it takes
/// the errors `o` of the override `over` beside its own `b`, and the program is checked again.
/// False when it can't.
fn seed(
    cx: &mut Ctx,
    (base, b): (DefId, Option<TyId>),
    (over, o): (DefId, Option<TyId>),
    args: &[TyId],
) -> bool {
    if generator(cx, base) || !generator(cx, over) || cx.error_outside(b, o).is_none() {
        return false;
    }
    let f = cx.fn_info(base);
    let site = f.ret_span.and_then(|s| cx.site_in(s, f.ret));
    let o = o.and_then(|e| in_base_terms(cx, over, e, args));
    match (site, o) {
        (Some(site), Some(o)) => cx.seed_site_with(site, o),
        _ => false,
    }
}

/// What the values of the generator or iterator method `d` returns throw (`Some(None)`:
/// nothing), in its class's terms; `None` when it returns neither.
fn value_errors(cx: &mut Ctx, d: DefId) -> Option<Option<TyId>> {
    let f = cx.fn_info(d);
    let (generator, declared, ret) = (f.is_generator, f.declared_throws, f.ret);
    if generator {
        return Some(match declared {
            Some(t) => cx.canon_error(t.ty),
            None => own_final(cx, d),
        });
    }
    let (_, args, _) = cx.generator_result_kind(ret)?;
    let e = args.get(1).copied();
    Some(cx.canon_error(e))
}

/// What generator `d` throws itself, without what it shares; `e` when it is written.
fn unshared(cx: &mut Ctx, d: DefId, e: Option<TyId>) -> Option<TyId> {
    let shared = cx.slot_errors.get(&d).map_or(0, Vec::len);
    if shared == 0 || cx.fn_info(d).declared_throws.is_some() {
        return e;
    }
    let mut srcs = cx.fn_info(d).throw_srcs.clone();
    srcs.truncate(srcs.len().saturating_sub(shared));
    srcs_final(cx, &srcs)
}

fn report(cx: &mut Ctx, (base, b): (DefId, Option<TyId>), (over, o): (DefId, Option<TyId>)) {
    let name = |cx: &Ctx, d: DefId| {
        let n = &cx.fn_info(d).name;
        n.rsplit("::").next().unwrap_or(n).to_string()
    };
    // What it throws itself, if that is where it differs.
    let own = unshared(cx, over, o);
    let o = if own == b { o } else { own };
    let params = cx.fn_info(over).generics.names.clone();
    let throws = |cx: &Ctx, e: Option<TyId>| match e {
        Some(e) => format!("throws `{}`", cx.display_in(e, &params)),
        None => "throws nothing".to_string(),
    };
    let (bn, on) = (name(cx, base), name(cx, over));
    let (bt, ot) = (throws(cx, b), throws(cx, o));
    let never = cx.ty.never;
    let both = cx.join_errors(b, o).unwrap_or(never);
    let ret = cx.fn_info(over).ret;
    let want = cx.with_generator_error(ret, both);
    let want = cx.display_in(want, &params);
    let (at, base_at) = (cx.fn_info(over).name_span, cx.fn_info(base).name_span);
    cx.error(
        Diagnostic::error(
            format!("the generator of `{on}` {ot}, but that of `{bn}`, which it overrides, {bt}"),
            at,
        )
        .with_label(base_at, "the overridden method")
        .with_note(format!(
            "TypeScript allows this; Velt doesn't yet because the error type is part of a generator's type, and a call through the base class reads the result of either method: write the same one in both results, `{want}`"
        )),
    );
}
