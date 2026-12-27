//! Types that are one but for what the functions in them throw. A function type written without
//! `throws` has an error type of its own at each place it is written (`crate::throws::fn_types`),
//! so two inline spellings of one record or object type are two types to the interner, while a
//! value of one is a value of the other: a write to a `Record<string, (n: number) => string>` may
//! be to any record of that type, however it is spelled there.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// Are `a` and `b` object types written out whose fields have other names? Then they are no one
/// type, however they are compared: most pairs a program asks about, told before their fields are.
pub(super) fn other_names(cx: &Ctx, a: TyId, b: TyId) -> bool {
    let anon = |t: TyId| match *cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx.adt(d).filter(|x| x.kind == AdtKind::Anon),
        _ => None,
    };
    let (Some(x), Some(y)) = (anon(a), anon(b)) else {
        return false;
    };
    x.fields.len() != y.fields.len()
        || (x.fields.iter()).any(|f| !y.fields.iter().any(|g| f.name == g.name))
}

/// Are `a` and `b` one type but for what the functions in them throw? Not for two constructor
/// types (`new (n: number) => A`): a constructor value is the class whichever type it is given,
/// so a conversion of one has no copy anyone could tell.
pub(super) fn one_but_throws(cx: &mut Ctx, a: TyId, b: TyId) -> bool {
    !cx.is_ctor_type(a) && alike(cx, a, b, &mut FxHashSet::default())
}

/// [`one_but_throws`] of any two types. `asked`: the pairs compared already, or being compared
/// (recursive types). One that differed ended the whole comparison, so each is compared once,
/// however many ways lead to it.
fn alike(cx: &mut Ctx, a: TyId, b: TyId, asked: &mut FxHashSet<(TyId, TyId)>) -> bool {
    if a == b || !asked.insert((a, b)) {
        return true;
    }
    crate::check_work::add_alike_pair();
    let (ka, kb) = (cx.ty.kind(a), cx.ty.kind(b));
    if std::mem::discriminant(ka) != std::mem::discriminant(kb) {
        return false;
    }
    let pairs = match (ka, kb) {
        (TyKind::Adt(d, x), TyKind::Adt(e, y)) if d != e => {
            let (d, e, x, y) = (*d, *e, x.clone(), y.clone());
            if !same_names(cx, d, e) {
                return false;
            }
            let (xs, ys) = (cx.anon_field_tys(d), cx.anon_field_tys(e));
            (xs.into_iter().zip(ys))
                .map(|(f, g)| (cx.subst(f, &x), cx.subst(g, &y)))
                .collect()
        }
        _ => {
            let ((sa, ca), (sb, cb)) = (parts(cx, ka), parts(cx, kb));
            if sa != sb {
                return false;
            }
            ca.into_iter().zip(cb).collect::<Vec<_>>()
        }
    };
    pairs.into_iter().all(|(x, y)| alike(cx, x, y, asked))
}

/// What two types that are [`one_but_throws`] have the same of.
#[derive(PartialEq, Eq, Hash)]
pub(super) enum Shape {
    /// The fields of an object type written out ([`same_names`]).
    Fields(Vec<(String, bool)>),
    /// Any other type, with `never` for the types in it.
    Kind(TyKind),
}

/// The [`Shape`] of `t`.
pub(super) fn shape(cx: &Ctx, t: TyId) -> Shape {
    let kind = cx.ty.kind(t);
    if let TyKind::Adt(d, _) = kind {
        if let Some(a) = cx.adt(*d).filter(|a| a.kind == AdtKind::Anon) {
            let fields = a.fields.iter().map(|f| (f.name.clone(), f.optional));
            return Shape::Fields(fields.collect());
        }
    }
    Shape::Kind(parts(cx, kind).0)
}

/// `k` with `never` for the types in it, and those types but what a function or promise throws.
fn parts(cx: &Ctx, k: &TyKind) -> (TyKind, Vec<TyId>) {
    let never = cx.ty.never;
    let mut k = k.clone();
    if let TyKind::FnPtr { throws: e, .. } | TyKind::Promise(_, e) = &mut k {
        *e = never;
    }
    let mut out = vec![];
    let shape = crate::types::map_children(&k, &mut |x| {
        out.push(x);
        never
    });
    (shape, out)
}

/// Are `a` and `b` object types written out, with the same fields?
fn same_names(cx: &Ctx, a: DefId, b: DefId) -> bool {
    let anon = |d: DefId| cx.adt(d).filter(|x| x.kind == AdtKind::Anon);
    let (Some(x), Some(y)) = (anon(a), anon(b)) else {
        return false;
    };
    x.fields.len() == y.fields.len()
        && (x.fields.iter().zip(&y.fields))
            .all(|(f, g)| (&f.name, f.optional) == (&g.name, g.optional))
}
