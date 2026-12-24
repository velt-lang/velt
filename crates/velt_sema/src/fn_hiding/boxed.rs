//! The functions a program holds as dynamic values, and which of them may be stored as a type
//! listing fewer parameters than they take (`fn_hiding`'s dynamic hides).

use super::{arity, instances};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The function types of the values the program converts to a dynamic type (`ToDyn`), those in the
/// members of an object among them (`Reflect.get` reads one), those of the std code it has
/// included: one in a generic body at each type its instantiations make (`instances`).
pub(super) fn boxed_fns(cx: &mut Ctx) -> Vec<TyId> {
    let mut boxed = rustc_hash::FxHashSet::default();
    // A check by units has all of std: what a function the program doesn't reach converts is
    // no value of the program's.
    crate::body::lazy_std::prepare_walk(cx);
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let Some(crate::hir::Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        crate::visit_ref::exprs(&f.body.block, &mut |e: &crate::hir::Expr| {
            if let crate::hir::ExprKind::ToDyn { expr, .. } = &e.kind {
                boxed.insert((expr.ty, Some(DefId(i as u32))));
            }
        });
    }
    let mut held: rustc_hash::FxHashMap<TyId, Vec<TyId>> = Default::default();
    let mut found = rustc_hash::FxHashSet::default();
    for (t, d) in boxed {
        let fns = held.entry(t).or_insert_with(|| held_fns(cx, t));
        found.extend(fns.iter().map(|&f| (f, d)));
    }
    let mut items: Vec<(TyId, Option<DefId>)> = found.into_iter().collect();
    items.sort_unstable_by_key(|(t, d)| (t.0, d.map(|d| d.0)));
    let open = items.iter().any(|(t, _)| instances::has_param(cx, *t));
    let insts = match open {
        true => instances::of(cx, &items),
        false => vec![None; items.len()],
    };
    let mut out = rustc_hash::FxHashSet::default();
    for ((t, _), i) in items.into_iter().zip(insts) {
        match i {
            Some(ts) if instances::has_param(cx, t) => out.extend(ts),
            _ => {
                out.insert(t);
            }
        }
    }
    out.into_iter().collect()
}

/// The function types a value of type `t` holds: `t` itself, or those of its members, elements and
/// the type arguments of a class (a `Map`'s values).
fn held_fns(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let mut out = vec![];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut work = vec![t];
    while let Some(t) = work.pop() {
        if !seen.insert(t) || seen.len() > 64 {
            continue;
        }
        out.extend(cx.fn_types_in(t));
        if let TyKind::Adt(d, args) = cx.ty.kind(t).clone() {
            work.extend(args.iter().copied());
            let class = cx.class_of(t).is_some();
            let fields = cx.adt(d).filter(|_| class).map(|a| {
                let own = a.fields.iter().map(|f| f.ty);
                own.collect::<Vec<_>>()
            });
            for f in fields.unwrap_or_default() {
                work.push(cx.subst(f, &args));
            }
        }
    }
    out.retain(|&f| arity(cx, f).is_some());
    out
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
