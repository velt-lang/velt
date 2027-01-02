//! The heap part of [`super`], by type: a value of type `T` that crosses a thread boundary
//! takes everything it reaches with it — its fields (a subclass's too), elements, map values,
//! payloads, a `shared` or `Mutex` value, an interface value's implementors. The function types
//! found there are the *crossing* function types: a closure stored in the heap whose type has
//! the same shape may be one of those values. A field of a function type of the program's is
//! followed by what is stored in it instead (`Dynamic::fn_fields`, #6013).
//!
//! Generic parameters are not followed: where a generic function passes on a value of type
//! `T`, the value came from a caller, where the graph follows it with its concrete type.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{TyId, TyKind};
use crate::names_cause::holds_no_cause;
use crate::names_errors::errors_field;

use super::graph::{fn_field_key, FieldKey, Why};

/// Is `t` a function type, or one that may be null?
pub(super) fn fn_like(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
        TyKind::Option(x, _) => matches!(cx.ty.kind(*x), TyKind::FnPtr { .. } | TyKind::Closure(_)),
        _ => false,
    }
}

/// The function types reachable from the crossing types `roots`, each with the preferred root
/// that reaches it (`Why::rank`). `seen` (each type walked, with the reason it was walked for)
/// carries over between calls (the roots only grow); a type is walked again for a better reason,
/// so a function type a library type happens to hold first keeps the program's reason found
/// after it. The fields of a dynamic type (`any`,
/// `unknown`) they reach go to `dynamic`.
pub(super) fn crossing_fns(
    cx: &mut Ctx,
    roots: &[(TyId, Why)],
    below: &FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
    seen: &mut FxHashMap<TyId, Why>,
    out: &mut FxHashMap<TyId, Why>,
    dynamic: &mut Dynamic,
) {
    for &(root, why) in roots {
        let w = Why {
            via: Some(root),
            ..why
        };
        let mut work = vec![root];
        while let Some(t) = work.pop() {
            if matches!(cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
                if out.get(&t).is_none_or(|old| w.before(old, cx)) {
                    out.insert(t, w);
                }
                continue;
            }
            if seen.get(&t).is_some_and(|old| !w.before(old, cx)) {
                continue;
            }
            seen.insert(t, w);
            match cx.ty.kind(t).clone() {
                // It may be whatever the program threw. Of the library's own, what crosses is what
                // its functions are given.
                TyKind::Adt(..) if cx.hides_thrown(t) => {
                    if !w.library {
                        dynamic.thrown.push(Why { error: false, ..w });
                        // And whatever error it is, the `cause` the program gave it.
                        if let Some((d, _)) = crate::names_cause::options_field(cx) {
                            if !holds_no_cause(cx, d) {
                                dynamic.fields_of(cx, d, &[], w);
                            }
                        }
                    }
                }
                TyKind::Adt(d, args) if !holds_no_cause(cx, d) => {
                    let subs = below.get(&d).map(Vec::as_slice).unwrap_or(&[]);
                    // A field of a dynamic type holds what the program stores there (#4688); a
                    // library's own value, what the library does.
                    if !w.library {
                        dynamic.fields_of(cx, d, &args, w);
                        subs.iter().for_each(|&s| dynamic.fields_of(cx, s, &[], w));
                    }
                    // A field of a function type takes the closures stored in it (#6013).
                    if dynamic.by_field && !w.library {
                        dynamic.fn_fields_of(cx, d, subs, w);
                        let by_type = |cx: &Ctx, d, i| {
                            fn_field_key(cx, d, i).is_none()
                                && !dynamic.by_store.is_some_and(|l| l.contains_key(&(d, i)))
                        };
                        work.extend(adt_parts_where(cx, d, &args, subs, &by_type));
                        continue;
                    }
                }
                // One error type for all says nothing of what crosses: it is looked at then.
                TyKind::Promise(_, e)
                    if (is_dynamic(cx, e) || cx.hides_thrown(e)) && !cx.no_errors(e) =>
                {
                    dynamic.thrown.push(Why { error: false, ..w });
                }
                _ => {}
            }
            work.extend(crossing_parts(cx, t, below));
        }
    }
}

/// The types a crossing value of type `t` takes along ([`crossing_fns`]): those of what it holds,
/// or may hold as a class extending its own or an implementation of its interface.
fn crossing_parts(
    cx: &mut Ctx,
    t: TyId,
    below: &FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
) -> Vec<TyId> {
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_) => vec![],
        TyKind::Adt(..) if cx.hides_thrown(t) => vec![],
        // No error of the program has a `cause`, which may be any value.
        TyKind::Adt(d, _) if holds_no_cause(cx, d) => vec![],
        TyKind::Adt(d, args) => {
            let subs = below.get(&d).map(Vec::as_slice).unwrap_or(&[]);
            adt_parts_below(cx, d, &args, subs)
        }
        TyKind::Dyn(iface, _) => (cx.impls.iter())
            .filter(|i| i.iface == iface && cx.has_impl(i))
            .map(|i| i.ty)
            .collect(),
        // What it rejects with is a value the program threw (`throws_dynamic`).
        TyKind::Promise(v, e) if is_dynamic(cx, e) || cx.hides_thrown(e) => vec![v],
        k => crate::types::contents(&k),
    }
}

/// The types reached from `roots` as [`crossing_fns`] does, whatever the reason: the function types,
/// and all others.
pub(super) fn crossing_types(
    cx: &mut Ctx,
    roots: &[TyId],
    below: &FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
) -> (Vec<TyId>, FxHashSet<TyId>) {
    let (mut fns, mut seen) = (vec![], FxHashSet::default());
    let mut work = roots.to_vec();
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        match matches!(cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
            true => fns.push(t),
            false => work.extend(crossing_parts(cx, t, below)),
        }
    }
    (fns, seen)
}

/// The fields of a dynamic type that crossing values hold ([`crossing_fns`]).
#[derive(Default)]
pub(super) struct Dynamic<'a> {
    /// Elements of fields whose stores the graph follows, when walking for closures.
    pub by_store: Option<&'a super::elements::Elements>,
    pub stored: Vec<(usize, Why)>,
    /// The names of those of a dynamic type itself, each with why its object crosses.
    pub fields: Vec<(String, Why)>,
    /// The names of those that are a container of dynamic values (an `any[]`), which take what the
    /// program puts in them (`super::containers`).
    pub containers: Vec<(String, Why)>,
    /// Why an object crosses that has a field holding dynamic values some other way (a
    /// `Box<any>`), which take what the program made dynamic.
    pub holders: Vec<Why>,
    /// Do the fields of a function type go to `fn_fields`, and not their types to the function
    /// types reached?
    by_field: bool,
    /// The fields of a function type that are told by what is stored in them, each with the
    /// function type and why its object crosses.
    pub fn_fields: Vec<(FieldKey, TyId, Why)>,
    /// Why a promise crosses that rejects with a dynamic type.
    pub thrown: Vec<Why>,
}

impl Dynamic<'_> {
    /// One that collects the fields of a function type.
    pub fn with_fn_fields() -> Self {
        Dynamic {
            by_field: true,
            ..Dynamic::default()
        }
    }

    /// The fields of a function type of `d` and of the classes that extend it.
    fn fn_fields_of(
        &mut self,
        cx: &Ctx,
        d: crate::hir::DefId,
        below: &[crate::hir::DefId],
        why: Why,
    ) {
        for &d in std::iter::once(&d).chain(below) {
            let DefInfo::Adt(a) = &cx.info[d.0 as usize] else {
                continue;
            };
            for (i, f) in a.fields.iter().enumerate() {
                if let Some(nodes) = self.by_store.and_then(|l| l.get(&(d, i as u32))) {
                    self.stored.extend(nodes.iter().map(|&n| (n, why)));
                    continue;
                }
                if let Some(key) = fn_field_key(cx, d, i as u32) {
                    let ty = match cx.ty.kind(f.ty) {
                        TyKind::Option(x, _) => *x,
                        _ => f.ty,
                    };
                    self.fn_fields.push((key, ty, why));
                }
            }
        }
    }

    /// The fields of `d<args>` (`args` empty: not known).
    fn fields_of(&mut self, cx: &mut Ctx, d: crate::hir::DefId, args: &[TyId], why: Why) {
        let DefInfo::Adt(a) = &cx.info[d.0 as usize] else {
            return;
        };
        let std = cx.scopes[a.module].is_std;
        // The value of an error that carries one was thrown.
        if std && a.name == "ThrownValue" {
            self.thrown.push(why);
            return;
        }
        // What promises were rejected with (an `AggregateError`'s `errors`) was thrown.
        let known = a.fields.iter().filter_map(|f| errors_field(cx, f));
        if known.flatten().any(|&t| is_dynamic(cx, t)) {
            self.thrown.push(why);
        }
        let kept = a.fields.iter().map(|f| match errors_field(cx, f) {
            Some(_) => (f.name.clone(), cx.ty.never),
            None => (f.name.clone(), f.ty),
        });
        let fields: Vec<_> = kept.collect();
        for (i, (name, declared)) in fields.into_iter().enumerate() {
            let why = Why {
                field: Some((d, i as u32)),
                ..why
            };
            if is_dynamic(cx, declared) {
                self.fields.push((name, why));
                continue;
            }
            let ty = match args {
                // A std type's own containers hold what its type arguments say where it is.
                _ if std => declared,
                [] => declared,
                _ => cx.subst(declared, args),
            };
            if is_dynamic(cx, ty) {
                self.holders.push(why);
            } else if holds_dynamic_values(cx, ty) {
                match !std && super::containers::followed(cx, ty) {
                    true => self.containers.push((name, why)),
                    false => self.holders.push(why),
                }
            }
        }
    }
}

/// Is `t` an array, a map, a tuple or a union holding values of a dynamic type?
fn holds_dynamic_values(cx: &Ctx, t: TyId) -> bool {
    // A union's members (`string | unknown[]`) are its variants' values.
    if let Some(members) = union_members(cx, t) {
        return members.into_iter().any(|p| holds_dynamic_values(cx, p));
    }
    match cx.ty.kind(t) {
        TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) | TyKind::Option(..) => {
            (crate::types::contents(cx.ty.kind(t)).into_iter())
                .any(|p| is_dynamic(cx, p) || holds_dynamic_values(cx, p))
        }
        // `Record<string, unknown>`, `Box<any>`, `Map<string, unknown[]>`.
        TyKind::Adt(d, args) => args.iter().any(|&p| {
            is_dynamic(cx, p)
                || (super::containers::std_type(cx, *d) && holds_dynamic_values(cx, p))
        }),
        _ => false,
    }
}

/// What the variants of union `t` hold, as the union's declaration says, but for what mentions
/// another union (or itself); none for another type.
pub(super) fn union_members(cx: &Ctx, t: TyId) -> Option<Vec<TyId>> {
    let TyKind::Adt(d, _) = cx.ty.kind(t) else {
        return None;
    };
    let DefInfo::Enum(e) = &cx.info[d.0 as usize] else {
        return None;
    };
    let members: Vec<TyId> = (e.variants.iter())
        .flat_map(|v| v.payload.iter().copied())
        .collect();
    let plain = |m: &TyId| {
        let mut union = false;
        cx.ty.visit(*m, &mut |k| {
            union |= matches!(k, TyKind::Adt(x, _) if matches!(cx.info[x.0 as usize], DefInfo::Enum(_)))
        });
        !union
    };
    Some(members.into_iter().filter(plain).collect())
}

/// What a value of class, struct or union `d<args>` holds ([`adt_parts_below`], with every
/// class that extends `d`).
pub(super) fn adt_parts(cx: &mut Ctx, d: crate::hir::DefId, args: &[TyId]) -> Vec<TyId> {
    let below = cx.local_async.below(cx);
    adt_parts_below(cx, d, args, below.get(&d).map_or(&[], |b| b))
}

/// What a value of class, struct or union `d<args>` holds: its fields (with those of every
/// subclass in `below`, whose own parameters are not followed) or its variants' payloads. The
/// classes come from a map built once ([`subclass_map`]), where a walk over every definition per
/// class would cost too much.
pub(super) fn adt_parts_below(
    cx: &mut Ctx,
    d: crate::hir::DefId,
    args: &[TyId],
    below: &[crate::hir::DefId],
) -> Vec<TyId> {
    adt_parts_where(cx, d, args, below, &|_, _, _| true)
}

/// What a value of type `t` holds, as its type says (an interface's implementations are the
/// caller's to add): not what a function or a promise in it may throw. All of them name the one
/// class `Error`, whose `cause` may be any value, and so may what a `ThrownValue` carries: every
/// class with a callback could hold anything. What a promise may reject with is asked apart
/// ([`super::rejected`]).
pub(super) fn held_parts(cx: &mut Ctx, t: TyId, below: &[crate::hir::DefId]) -> Vec<TyId> {
    match cx.ty.kind(t).clone() {
        TyKind::Adt(d, args) => {
            let carrier = |c: &crate::hir::DefId| match &cx.info[c.0 as usize] {
                DefInfo::Adt(a) => a.name == "ThrownValue" && cx.scopes[a.module].is_std,
                _ => false,
            };
            let below: Vec<_> = (below.iter().copied()).filter(|c| !carrier(c)).collect();
            adt_parts_below(cx, d, &args, &below)
        }
        TyKind::FnPtr {
            mut params,
            ret,
            throws,
            ..
        } if cx.hides_thrown(throws) => {
            params.push(cx.ty.promise_payload(ret).unwrap_or(ret));
            params
        }
        TyKind::Promise(v, e) if cx.hides_thrown(e) => vec![v],
        k => crate::types::contents(&k),
    }
}

/// The types of what field `f` holds: its own, or for the `errors` of an `AggregateError` those of
/// the reasons it can have, where they are known. A dynamic one was thrown (`Dynamic::fields_of`).
fn held(cx: &Ctx, f: &crate::defs::FieldInfo) -> Vec<TyId> {
    match errors_field(cx, f) {
        Some(known) => known
            .iter()
            .copied()
            .filter(|&t| !is_dynamic(cx, t))
            .collect(),
        None => vec![f.ty],
    }
}

/// [`adt_parts_below`], without the fields (a class or object type, and the index) `keep` leaves
/// out.
fn adt_parts_where(
    cx: &mut Ctx,
    d: crate::hir::DefId,
    args: &[TyId],
    below: &[crate::hir::DefId],
    keep: &dyn Fn(&Ctx, crate::hir::DefId, u32) -> bool,
) -> Vec<TyId> {
    // A `Record`'s accessors (`Object.defineProperty`) hold closures only in a program that
    // defines accessors; elsewhere the field is always `null`, and its function types stand
    // for no closure of the program.
    let record = Some(d) == cx.prelude_adt("Record") && !cx.objects.record_accessors;
    // No error of the program has a `cause`, which may be any value.
    if holds_no_cause(cx, d) {
        return vec![];
    }
    let raw: Vec<TyId> = match &cx.info[d.0 as usize] {
        DefInfo::Adt(a) => (a.fields.iter().enumerate())
            .filter(|(i, f)| !(record && f.name == "accessors") && keep(cx, d, *i as u32))
            .flat_map(|(_, f)| held(cx, f))
            .collect(),
        DefInfo::Enum(e) => e
            .variants
            .iter()
            .flat_map(|v| v.payload.iter().copied())
            .collect(),
        _ => vec![],
    };
    let mut out: Vec<TyId> = raw.into_iter().map(|t| cx.subst(t, args)).collect();
    for &s in below {
        if let DefInfo::Adt(a) = &cx.info[s.0 as usize] {
            let kept = (a.fields.iter().enumerate()).filter(|(i, _)| keep(cx, s, *i as u32));
            out.extend(kept.flat_map(|(_, f)| held(cx, f)));
        }
    }
    out
}

/// Every class that extends another, directly or not, by that other class ([`subclasses`] for
/// every class at once): one walk over the definitions instead of one per class.
///
/// In the app's stage of a check by units, std's classes come from its unit's summary (reading
/// every definition would decode all of std's unit), those of the modules the program loads
/// (`lazy_std::exists`), the app's added after them.
pub(in crate::ownership) fn subclass_map(
    cx: &Ctx,
) -> FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>> {
    match cx.units_stage {
        crate::units::Stage::App => {
            let mut out = cx.unit_sums.subclasses.clone();
            for below in out.values_mut() {
                below.retain(|&s| crate::body::lazy_std::exists(cx, s));
            }
            add_subclasses(cx, &mut out, cx.unit_base as usize);
            out
        }
        _ => subclasses_from(cx, 0),
    }
}

/// [`subclass_map`] of the definitions from `from` on (std's, for its unit's summary:
/// `units::finish_std`).
pub(crate) fn subclasses_from(
    cx: &Ctx,
    from: usize,
) -> FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>> {
    let mut out = FxHashMap::default();
    add_subclasses(cx, &mut out, from);
    out
}

fn add_subclasses(
    cx: &Ctx,
    out: &mut FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
    from: usize,
) {
    let base_of = |i: usize| match &cx.info[i] {
        DefInfo::Adt(a) => a.base.and_then(|b| match cx.ty.kind(b) {
            TyKind::Adt(bd, _) => Some(*bd),
            _ => None,
        }),
        _ => None,
    };
    crate::check_work::add_class_steps(cx.info.len() - from);
    for i in from..cx.info.len() {
        let mut b = base_of(i);
        let mut hops = 0;
        while let (Some(bd), true) = (b, hops <= 64) {
            out.entry(bd).or_default().push(crate::hir::DefId(i as u32));
            hops += 1;
            b = base_of(bd.0 as usize);
        }
    }
}

/// Every class that extends `d`, directly or not, as [`super::WholeProgram`] found them.
pub(super) fn subclasses(cx: &Ctx, d: crate::hir::DefId) -> Vec<crate::hir::DefId> {
    let below = cx.local_async.below(cx);
    below.get(&d).cloned().unwrap_or_default()
}

/// Every class that extends `d`, directly or not: a walk over every definition, so what asks it of
/// each type the program holds takes [`subclass_map`] once instead. For checks that run while
/// classes are still made: [`subclasses`] keeps what it found.
pub(crate) fn subclasses_now(cx: &Ctx, d: crate::hir::DefId) -> Vec<crate::hir::DefId> {
    if cx.units_stage == crate::units::Stage::App {
        // From std's summary and the app's definitions ([`subclass_map`]).
        let mut out = cx.unit_sums.subclasses.get(&d).cloned().unwrap_or_default();
        out.retain(|&s| crate::body::lazy_std::exists(cx, s));
        let mut app = FxHashMap::default();
        add_subclasses(cx, &mut app, cx.unit_base as usize);
        out.extend(app.remove(&d).unwrap_or_default());
        return out;
    }
    let base_of = |i: usize| match &cx.info[i] {
        DefInfo::Adt(a) => a.base.and_then(|b| match cx.ty.kind(b) {
            TyKind::Adt(bd, _) => Some(*bd),
            _ => None,
        }),
        _ => None,
    };
    let mut out = vec![];
    crate::check_work::add_class_steps(cx.info.len());
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let mut b = base_of(i);
        let mut hops = 0;
        while let Some(bd) = b {
            if bd == d {
                out.push(crate::hir::DefId(i as u32));
                break;
            }
            hops += 1;
            if hops > 64 {
                break;
            }
            b = base_of(bd.0 as usize);
        }
    }
    out
}

/// Does `t` mention a generic parameter?
pub(super) fn mentions_param(cx: &Ctx, t: TyId) -> bool {
    cx.ty.mentions_param(t)
}

/// Does `t` mention a dynamic type (`any`, `unknown`, `object`, `Function`), which may hold any
/// value, a closure included? Not as what a function throws or a promise rejects with: only
/// what the program throws comes out there ([`throws_dynamic`]).
pub(super) fn mentions_dynamic(cx: &Ctx, t: TyId) -> bool {
    dynamic_parts(cx, t).0
}

/// Does `t` mention a function that throws, or a promise that rejects with, a dynamic type: the
/// `any` of a call through `any` (`throws::any_calls`), most often?
pub(super) fn throws_dynamic(cx: &Ctx, t: TyId) -> bool {
    dynamic_parts(cx, t).1
}

/// Is a dynamic type mentioned in `t` as a value, and as an error?
fn dynamic_parts(cx: &Ctx, t: TyId) -> (bool, bool) {
    let (mut value, mut error) = (false, false);
    if cx.any.is_none() {
        return (value, error);
    }
    let mut seen = rustc_hash::FxHashSet::default();
    let mut work = vec![(t, false)];
    while let Some((t, thrown)) = work.pop() {
        if !seen.insert((t, thrown)) {
            continue;
        }
        if thrown && cx.hides_thrown(t) {
            error = true;
            continue;
        }
        if is_dynamic(cx, t) {
            value |= !thrown;
            error |= thrown;
            continue;
        }
        match cx.ty.kind(t) {
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => {
                work.extend(params.iter().chain([ret]).map(|&p| (p, thrown)));
                work.push((*throws, true));
            }
            &TyKind::Promise(v, e) => work.extend([(v, thrown), (e, true)]),
            k => work.extend(crate::types::children(k).into_iter().map(|p| (p, thrown))),
        }
    }
    (value, error)
}

/// Is `t` itself a dynamic type (`any`, `unknown`, `object`, `Function`, or one of them or
/// `null`), so that a value converted to it is a dynamic value? `AsyncIterator<T, unknown>`
/// mentions one but is not.
pub(super) fn is_dynamic(cx: &Ctx, t: TyId) -> bool {
    let Some(defs) = cx.any else {
        return false;
    };
    let dynamic = |t: TyId| {
        matches!(cx.ty.kind(t), TyKind::Dyn(d, _)
            if *d == defs.any || *d == defs.unknown || *d == defs.object || *d == defs.function)
    };
    match cx.ty.kind(t) {
        TyKind::Option(x, _) => dynamic(*x),
        _ => dynamic(t),
    }
}

/// Does converting a function of type `from` to `to` make what it returns dynamic: is `to` a
/// function type whose result (a returned `Promise<T>`'s `T` included) mentions a dynamic type
/// that `from`'s doesn't? `() => Job` as `() => unknown`: each call's result is a dynamic value
/// the graph can't trace back to what the function returns.
pub(super) fn returns_newly_dynamic(cx: &Ctx, from: TyId, to: TyId) -> bool {
    let ret = |t: TyId| match cx.ty.kind(t) {
        TyKind::FnPtr { ret, .. } => Some(*ret),
        TyKind::Option(x, _) => match cx.ty.kind(*x) {
            TyKind::FnPtr { ret, .. } => Some(*ret),
            _ => None,
        },
        _ => None,
    };
    let Some(to_ret) = ret(to) else {
        return false;
    };
    mentions_dynamic(cx, to_ret) && !ret(from).is_some_and(|r| mentions_dynamic(cx, r))
}

/// Is a value of type `t` of unknown origin a dynamic value that may hold what was made dynamic
/// (and not a generic one, resolved through its instantiations)?
pub(super) fn dynamic_root(cx: &Ctx, t: TyId) -> bool {
    mentions_dynamic(cx, t) && !mentions_param(cx, t)
}

/// Does `t` mention a type parameter numbered `from` or above (a method's own, after its class's)?
pub(super) fn mentions_param_from(cx: &Ctx, t: TyId, from: u32) -> bool {
    let param = |k: &TyKind| matches!(k, TyKind::Param(i) if *i >= from);
    cx.ty.mentions_param(t) && cx.ty.any_in(t, &mut |_, k| param(k))
}

/// The classes that extend `d` directly, each with the base type it names (`Base<number>`).
pub(super) fn direct_subclasses(cx: &Ctx, d: crate::hir::DefId) -> Vec<(crate::hir::DefId, TyId)> {
    let mut out = vec![];
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        if let DefInfo::Adt(a) = &cx.info[i] {
            if let Some(b) = a.base {
                if matches!(cx.ty.kind(b), TyKind::Adt(bd, _) if *bd == d) {
                    out.push((crate::hir::DefId(i as u32), b));
                }
            }
        }
    }
    out
}

/// Can a closure of type `lit` be a value of the crossing function type `f`? Same parameter
/// shapes, both results promises (or both not) and, when not, both `void` (or both not);
/// generic parameters match anything (a result of a type parameter either way), and what a
/// function throws, or a promise rejects or resolves with, is not compared (a function value may
/// be adapted to a wider one).
pub(super) fn may_be(cx: &Ctx, lit: TyId, f: TyId) -> bool {
    match (cx.ty.kind(lit), cx.ty.kind(f)) {
        (_, TyKind::Closure(_)) | (TyKind::Closure(_), _) => lit == f,
        (
            TyKind::FnPtr {
                params: p1,
                ret: r1,
                ..
            },
            TyKind::FnPtr {
                params: p2,
                ret: r2,
                ..
            },
        ) => {
            let promise = |t: &TyId| matches!(cx.ty.kind(*t), TyKind::Promise(..));
            // A function returning a value is never held where `void` is expected, nor the
            // reverse: a value-returning callback is retyped or wrapped in an adapter returning
            // `void` there (#694), which is the closure matched. A type parameter may be either.
            let unit = |t: &TyId| matches!(cx.ty.kind(*t), TyKind::Unit);
            let param = |t: &TyId| matches!(cx.ty.kind(*t), TyKind::Param(_));
            // A type parameter may be a promise, `void` or anything else.
            let either = param(r1) || param(r2);
            // A dynamic result is no number, string or other plain value: a function returning one
            // is never held where such a value is returned.
            let untyped = is_dynamic(cx, *r1) && !carries_fn(cx, *r2);
            p1.len() == p2.len()
                && !untyped
                && (promise(r1) == promise(r2) || either)
                && (promise(r1) || unit(r1) == unit(r2) || either)
                && p1.iter().zip(p2).all(|(a, b)| same_shape(cx, *a, *b, 0))
        }
        _ => false,
    }
}

fn same_shape(cx: &Ctx, a: TyId, b: TyId, depth: u32) -> bool {
    if a == b || depth > 16 {
        return true;
    }
    let (ka, kb) = (cx.ty.kind(a), cx.ty.kind(b));
    if matches!(ka, TyKind::Param(_)) || matches!(kb, TyKind::Param(_)) {
        return true;
    }
    let all = |xs: &[TyId], ys: &[TyId]| {
        xs.len() == ys.len()
            && xs
                .iter()
                .zip(ys)
                .all(|(x, y)| same_shape(cx, *x, *y, depth + 1))
    };
    match (ka, kb) {
        (TyKind::Adt(d1, a1), TyKind::Adt(d2, a2)) | (TyKind::Dyn(d1, a1), TyKind::Dyn(d2, a2)) => {
            d1 == d2 && all(a1, a2)
        }
        (TyKind::FnPtr { .. }, TyKind::FnPtr { .. }) => may_be(cx, a, b),
        _ => {
            std::mem::discriminant(ka) == std::mem::discriminant(kb)
                && all(&crate::types::children(ka), &crate::types::children(kb))
        }
    }
}

/// Can a value of type `t` hand a function to another thread: as [`carries_fn`], but a started
/// promise hands over only what it resolves or rejects with.
pub(super) fn hands_fn(cx: &Ctx, t: TyId) -> bool {
    match *cx.ty.kind(t) {
        TyKind::Promise(v, e) => carries_fn(cx, v) || carries_fn(cx, e),
        _ => carries_fn(cx, t),
    }
}

/// Can a value of type `t` carry a function across a thread boundary? Only a type built from
/// numbers, `bool`, `string`, literals, `symbol`, `void` and C pointers, through arrays, maps,
/// tuples, `| null` and unions of them, can't (#379): a std function that moves a `string` into
/// raw memory (`slotPut`) sends no closure, whatever else the graph joined to that string. Every
/// other type may: a function type, a type parameter, an interface or a dynamic value (`any`,
/// `unknown`, `object`), a class (a subclass may add a function field), a promise, a `shared`
/// value. Read-only, so the graph's builder can ask; a union's members are read from its
/// declaration, with its type arguments asked in their place.
pub(super) fn carries_fn(cx: &Ctx, t: TyId) -> bool {
    carries_fn_in(cx, t, false, &mut rustc_hash::FxHashSet::default())
}

/// [`carries_fn`] of `t`; `decl`: `t` is a member type in a union's declaration, whose type
/// parameters stand for the type arguments asked separately.
fn carries_fn_in(
    cx: &Ctx,
    t: TyId,
    decl: bool,
    seen: &mut rustc_hash::FxHashSet<(TyId, bool)>,
) -> bool {
    if !seen.insert((t, decl)) {
        return false;
    }
    if is_dynamic(cx, t) {
        return true;
    }
    match cx.ty.kind(t) {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Literal(_)
        | TyKind::Symbol
        | TyKind::Simd(_)
        | TyKind::Ptr(_) => false,
        TyKind::Param(_) => !decl,
        TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) | TyKind::Option(..) => {
            crate::types::contents(cx.ty.kind(t))
                .into_iter()
                .any(|p| carries_fn_in(cx, p, decl, seen))
        }
        TyKind::Adt(d, args) => match &cx.info[d.0 as usize] {
            DefInfo::Enum(e) => {
                let members = e.variants.iter().flat_map(|v| v.payload.iter().copied());
                let members: Vec<TyId> = members.collect();
                let args = args.clone();
                members
                    .into_iter()
                    .any(|p| carries_fn_in(cx, p, true, seen))
                    || args.into_iter().any(|a| carries_fn_in(cx, a, decl, seen))
            }
            _ => true,
        },
        _ => true,
    }
}

/// May a value of type `t` hold a function value: a function type, or a type with one among its
/// parts, a type parameter, an interface or a dynamic value (`any`, `unknown`, `object`), whose
/// contents aren't known? A `shared` value or a lock holds its own.
pub(in crate::ownership) fn may_hold_fn(cx: &mut Ctx, t: TyId) -> bool {
    may_hold_fn_in(cx, t, &mut rustc_hash::FxHashSet::default())
}

fn may_hold_fn_in(cx: &mut Ctx, t: TyId, seen: &mut rustc_hash::FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    if is_dynamic(cx, t) {
        return true;
    }
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Dyn(..) | TyKind::Param(_) => true,
        TyKind::Shared(_) => false,
        // No error of the program has a `cause`, which may be any value.
        TyKind::Adt(d, _) if holds_no_cause(cx, d) => false,
        k => cx
            .parts_of(k)
            .into_iter()
            .any(|p| may_hold_fn_in(cx, p, seen)),
    }
}
