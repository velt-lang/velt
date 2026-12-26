//! What the values a program holds as `any` are and hold, those converted in a generic body as the
//! sites instantiating it give them (`function box<T>(x: T): any`, the detail of a `CustomEvent`).

use super::key_sources::{methods, signature, Reached};
use crate::ctx::Ctx;
use crate::defs::AdtInfo;
use crate::hir::{AdtKind, TyId, TyKind};

/// The types of the values code can get from one of [`super::held_types`], in order, and the
/// members of the unions among them.
pub(crate) fn held_and_within(cx: &mut Ctx) -> Vec<TyId> {
    let mut reached = Reached::new(super::held_types(cx));
    let mut out = vec![];
    while let Some(t) = reached.next(cx, |_, _| false) {
        out.push(t);
        out.extend(cx.union_members(t).unwrap_or_default());
        for r in results(cx, t) {
            out.push(r);
            out.extend(cx.union_members(r).unwrap_or_default());
        }
    }
    out
}

/// What the walk leaves out of what the methods of a `t` return: all of it for an interface and a
/// class of std's (an iterator's `next()`), and the members of a union of the class's type parameters
/// at `any`, as which a call through `any` boxes them (velt_vir any_generator.rs `shared_member`).
fn results(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let (TyKind::Adt(d, args) | TyKind::Dyn(d, args)) = cx.ty.kind(t).clone() else {
        return vec![];
    };
    let class = |a: &&AdtInfo| a.kind == AdtKind::Class;
    let (results, known): (Vec<TyId>, bool) = match (cx.iface(d), cx.adt(d).filter(class)) {
        (Some(i), _) => (i.methods.iter().map(|m| m.ret).collect(), false),
        (_, Some(a)) => {
            let methods = methods(cx, a).into_iter();
            let results = methods.map(|(_, m)| signature(cx, m).1).collect();
            (results, !super::std_def(cx, d))
        }
        _ => return vec![],
    };
    let anys = cx.any_type().map(|any| vec![any; args.len()]);
    let mut out = vec![];
    for r in results {
        let shared = cx.union_members(r).is_some() && cx.has_type_params(r);
        let at_any = anys.as_ref().filter(|_| shared).map(|a| cx.subst(r, a));
        let own = (!known).then(|| cx.subst(r, &args));
        for r in at_any.into_iter().chain(own) {
            if !cx.has_type_params(r) {
                out.push(r);
            }
        }
    }
    out
}
