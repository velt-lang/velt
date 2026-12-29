//! The functions a program holds as dynamic values, and which of them may be stored as a type
//! listing fewer parameters than they take (`fn_hiding`'s dynamic hides).

use super::instances::Sites;
use super::{arity, instances};
use crate::body::lazy_std;
use crate::ctx::Ctx;
use crate::hir::{DefId, Expr, ExprKind, TyId, TyKind};

/// The function types of the values the program converts to a dynamic type (`ToDyn`), those in the
/// members of an object among them (`Reflect.get` reads one), those of the std code it has
/// included. One in a generic body is of each type its instantiations make (`instances`), a type
/// parameter itself too: `function box<T>(x: T): any { return x; }` (#6363).
pub(super) fn boxed_fns(cx: &mut Ctx, sites: &mut Sites) -> Vec<TyId> {
    let mut boxed = rustc_hash::FxHashSet::default();
    // A check by units has all of std: what a function the program doesn't reach converts is
    // no value of the program's.
    lazy_std::prepare_walk(cx);
    let cx_now = &*cx;
    let mut note = |d: DefId, std: bool, e: &Expr| {
        if let ExprKind::ToDyn { expr, .. } = &e.kind {
            // An interface value that std makes of a generic type (a `Map`'s iterator) is no
            // dynamic one, and std gives it to the program as that interface.
            let iface = std && cx_now.dynamic(e.ty).is_none();
            if !iface || !instances::holds_param(cx_now, expr.ty) {
                boxed.insert((expr.ty, Some(d)));
            }
        }
    };
    for i in lazy_std::walked(cx_now, cx_now.defs.len()) {
        let Some(crate::hir::Def::Fn(f)) = &cx_now.defs[i] else {
            continue;
        };
        let d = DefId(i as u32);
        let std = (cx_now.try_fn(d)).is_some_and(|f| cx_now.scopes[f.module].is_std);
        crate::visit_ref::exprs(&f.body.block, &mut |e| note(d, std, e));
    }
    // The initializers of fields, static ones, and the module's variables and constants.
    let code = lazy_std::walked(cx_now, cx_now.info.len());
    crate::inst_sites::for_each_init_of(&cx_now.ty, &cx_now.info, true, &code, &mut |_, d, e| {
        note(d, cx_now.declared_in_std(d), e)
    });
    // The types first, then what they hold: a `T` holds the functions its instantiations are.
    let mut items: Vec<(TyId, Option<DefId>)> = boxed.into_iter().collect();
    items.sort_unstable_by_key(|(t, d)| (t.0, d.map(|d| d.0)));
    let mut items: Vec<(TyId, Option<DefId>)> = (items.into_iter())
        .flat_map(|(t, d)| open_parts(cx, t).into_iter().map(move |p| (p, d)))
        .collect();
    items.sort_unstable_by_key(|(t, d)| (t.0, d.map(|d| d.0)));
    items.dedup();
    let (mut tys, unknown) = instances::of_all(cx, sites, &items);
    // One whose instantiations can't all be followed may hold what any type parameter stands for.
    if unknown {
        tys.extend(instances::type_args(cx, sites));
    }
    let mut out = held_fns(cx, tys);
    out.sort_unstable_by_key(|t| t.0);
    out
}

/// What of type `t` an instantiation has to be followed for: of one that mentions type parameters
/// the functions it holds and the parameters themselves (`{ list: T[]; run: () => T }`: `T` and
/// `() => T`), as nothing else in what it is made there is a function. Making every such type anew
/// at each instantiation was most of this list's cost (#7066).
fn open_parts(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    if !instances::has_param(cx, t) {
        return vec![t];
    }
    let mut out = vec![];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut work = vec![t];
    while let Some(p) = work.pop() {
        if !seen.insert(p) {
            continue;
        }
        // One that holds ever larger ones: as it is.
        if seen.len() == 512 {
            return vec![t];
        }
        if matches!(cx.ty.kind(p), TyKind::Param(_)) || is_fn(cx, p) {
            out.push(p);
        }
        held_parts(cx, p, &mut work);
    }
    out
}

/// Is `t` a function's type itself, or may it be where its type parameters are known?
fn is_fn(cx: &mut Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::FnPtr { .. } => true,
        TyKind::Op(..) => cx.has_type_params(t),
        _ => cx.is_overload_set(t) || cx.is_generic_fn(t),
    }
}

/// Adds to `work` the types of what a value of type `t` holds: members, elements, the type
/// arguments and fields of a class.
fn held_parts(cx: &mut Ctx, t: TyId, work: &mut Vec<TyId>) {
    match cx.ty.kind(t).clone() {
        TyKind::Adt(d, args) => {
            work.extend(args.iter().copied());
            let fields = cx.adt(d).map(|a| {
                let own = a.fields.iter().map(|f| f.ty);
                own.collect::<Vec<_>>()
            });
            for f in fields.unwrap_or_default() {
                work.push(cx.subst(f, &args));
            }
            work.extend(cx.union_members(t).unwrap_or_default());
        }
        TyKind::Array(x) | TyKind::Option(x, _) => work.push(x),
        TyKind::Tuple(xs) => work.extend(xs),
        // What a promise resolves and rejects with.
        TyKind::Map(k, v) | TyKind::Promise(k, v) => work.extend([k, v]),
        _ => {}
    }
}

/// The function types values of the types `tys` hold: those types themselves, or those of their
/// members, elements, and the type arguments and fields of a class (a `Map`'s values), wherever in
/// one the class is. A type several of them hold is looked into once: where all it holds was.
fn held_fns(cx: &mut Ctx, tys: impl IntoIterator<Item = TyId>) -> Vec<TyId> {
    let mut out = rustc_hash::FxHashSet::default();
    // The types of the walks that ended by themselves: all they hold is in `out`.
    let mut done = rustc_hash::FxHashSet::default();
    for t in tys {
        let mut seen = rustc_hash::FxHashSet::default();
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            // Types that hold ever larger ones end somewhere. What is left of such a walk may be
            // what a later one starts with, so that one looks into the types of this one again.
            if seen.len() == 512 {
                seen.clear();
                break;
            }
            if done.contains(&t) || !seen.insert(t) {
                continue;
            }
            crate::check_work::add_boxed_type();
            if is_fn(cx, t) && arity(cx, t).is_some() {
                out.insert(t);
            }
            held_parts(cx, t, &mut work);
        }
        done.extend(seen);
    }
    out.into_iter().collect()
}

/// May a function of type `f`, held as a dynamic value, be stored as a `t` that lists fewer
/// parameters than it takes: a rest one or more of them, where its first ones may take what `t`
/// passes and its result may convert to `t`'s? `rest_only`: a rest one (`adds_only_void`).
pub(super) fn may_hide(cx: &mut Ctx, f: TyId, t: TyId, rest_only: bool) -> bool {
    let (Some((nf, rf)), Some((nt, rt))) = (arity(cx, f), arity(cx, t)) else {
        return false;
    };
    if rt || (!rf && (rest_only || nf <= nt)) {
        return false;
    }
    match (cx.ty.kind(f).clone(), cx.ty.kind(t).clone()) {
        (
            TyKind::FnPtr {
                params: pf,
                ret: ff,
                ..
            },
            TyKind::FnPtr {
                params: pt,
                ret: ft,
                ..
            },
        ) => {
            pt.iter().zip(&pf).all(|(a, b)| may_convert(cx, *a, *b))
                && (ft == cx.ty.unit || may_convert(cx, ff, ft))
        }
        // A generic function: any of its instantiations.
        _ => true,
    }
}

/// May a value of type `a` convert to `b` through `any`, when the program runs? Not one of a
/// primitive type to another, or to an object; an object may be a view of another.
fn may_convert(cx: &mut Ctx, a: TyId, b: TyId) -> bool {
    let kind = |cx: &Ctx, t: TyId| match cx.ty.kind(cx.ty.core(t).unwrap_or(t)) {
        TyKind::Str => 1,
        TyKind::Bool => 2,
        TyKind::Float(_) | TyKind::Int(_) => 3,
        TyKind::Unit => 4,
        TyKind::Array(_) => 5,
        TyKind::FnPtr { .. } => 6,
        TyKind::Promise(..) => 7,
        // An object, a union, a dynamic value, a type parameter: may be any.
        _ => 0,
    };
    let (x, y) = (kind(cx, a), kind(cx, b));
    x == 0 || y == 0 || x == y
}
