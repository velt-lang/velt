//! The classes of which an object may be in a dynamic value, as far as the types tell: what
//! `x.constructor` of an `any` may give (`crate::static_tables`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, Expr, ExprKind, TyId, TyKind};

use crate::ownership::local_closures::walk::{self, Visit};

use super::graph::{self, Graph, Why};
use super::{instances, types};

/// Which classes an object in a dynamic value may be of, as far as the code made so far tells, for
/// those whose objects don't answer for their static members (`crate::static_tables`); `None`: any.
pub(crate) fn dynamic_classes(cx: &mut Ctx) -> Option<FxHashSet<DefId>> {
    crate::body::lazy_std::prepare_walk(cx);
    let mut g = graph::build(cx);
    let below = types::subclass_map(cx);
    graph::finish_fn_fields(cx, &mut g, &below);
    in_dynamic_values(cx, &g, &below)
}

/// The classes of which an object may be in a dynamic value: made one, held in one, or taken or
/// given by a function or a method called on one. `None` where any may be: a value of a type
/// parameter no call tells is made dynamic, or an object whose type arguments its type there hides
/// ([`hides_arguments`]).
pub(super) fn in_dynamic_values(
    cx: &mut Ctx,
    g: &Graph,
    below: &FxHashMap<DefId, Vec<DefId>>,
) -> Option<FxHashSet<DefId>> {
    let mut work: Vec<TyId> = vec![];
    let mut done = FxHashSet::default();
    for c in &g.dynamic {
        if done.insert((c.owner, c.from)) {
            let mut held = instances(cx, g, c.owner, c.from);
            if steps_dynamic(cx, c.owner) {
                held.retain(|&t| !types::mentions_param(cx, t));
            }
            work.extend(held);
        }
    }
    let mut out: FxHashSet<DefId> = FxHashSet::default();
    let mut seen_types: FxHashSet<TyId> = FxHashSet::default();
    let (mut seen, mut fns) = (FxHashMap::default(), FxHashMap::default());
    if work.iter().any(|&t| types::mentions_param(cx, t)) {
        return None;
    }
    // One of a type parameter (a generic class's field) is left out below: what the class is made
    // with is held by its object.
    work.extend(made_in_initializers(cx));
    while !work.is_empty() {
        work.retain(|&t| seen_types.insert(t) && !types::mentions_param(cx, t));
        let roots: Vec<_> = (work.drain(..))
            .map(|t| (t, Why::at(Span::default())))
            .collect();
        let dynamic = &mut types::Dynamic::default();
        types::crossing_fns(cx, &roots, below, &mut seen, &mut fns, dynamic);
        if seen.keys().any(|&t| hides_arguments(cx, t, below)) {
            return None;
        }
        for &t in fns.keys() {
            if let TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } = cx.ty.kind(t)
            {
                work.extend(params.iter().chain([ret, throws]));
            }
        }
        let mut classes: Vec<DefId> = vec![];
        for t in seen.keys() {
            if let TyKind::Adt(d, args) = cx.ty.kind(*t) {
                work.extend(args);
                classes.push(*d);
                classes.extend(below.get(d).into_iter().flatten());
            }
        }
        for d in classes {
            if out.insert(d) {
                work.extend(signatures(cx, d));
            }
        }
        work.retain(|t| !seen_types.contains(t));
    }
    Some(out)
}

/// May a value of type `t` be an object of a generic class though `t` doesn't tell its type arguments:
/// a `Base` that is a `Box<Parcel>`, for `class Box<T> extends Base`, or the same behind an interface?
/// What it holds may be of any class then.
fn hides_arguments(cx: &Ctx, t: TyId, below: &FxHashMap<DefId, Vec<DefId>>) -> bool {
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) => (below.get(d).into_iter().flatten())
            .any(|&s| cx.adt(s).is_some_and(|a| a.generics.len() > 0)),
        TyKind::Dyn(iface, _) if !types::is_dynamic(cx, t) => (cx.impls.iter())
            .any(|i| i.iface == *iface && cx.has_impl(i) && types::mentions_param(cx, i.ty)),
        _ => false,
    }
}

/// The types of what the initializers of the program's constants, static members and fields make
/// dynamic: they are in no function, so the graph doesn't walk them.
fn made_in_initializers(cx: &Ctx) -> Vec<TyId> {
    struct Made<'a, 'm>(&'a Ctx<'m>, Vec<TyId>);
    impl Visit for Made<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            if let ExprKind::ToDyn { expr: x, .. } = &e.kind {
                if types::is_dynamic(self.0, e.ty) {
                    self.1.push(x.ty);
                }
            }
        }
    }
    let mut made = Made(cx, vec![]);
    let own = |module: usize| !cx.scopes[module].is_std;
    for i in crate::body::lazy_std::walked(cx, cx.info.len()) {
        match &cx.info[i] {
            DefInfo::Global(g) if own(g.module) => {
                g.init.iter().for_each(|e| walk::expr(e, &mut made));
                if let Some(Def::Global(g)) = cx.defs.get(i).and_then(|d| d.as_ref()) {
                    walk::expr(&g.init, &mut made);
                }
            }
            DefInfo::Adt(a) if own(a.module) => {
                let fields = a.fields.iter().filter_map(|f| f.default.as_ref());
                let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
                (fields.chain(redefined)).for_each(|e| walk::expr(e, &mut made));
            }
            _ => {}
        }
    }
    made.1
}

/// Is `f` std's method that gives the value an iterator is at to a loop through `any`
/// (std/lang/hooks/any_walker.velt)? Only an iterator held as an `any` is asked, so what it gives is
/// of the type arguments of one there, which count as its own do. A record has such an iterator
/// in every program: nothing calls the method by name, which would say what it is one of.
fn steps_dynamic(cx: &Ctx, f: DefId) -> bool {
    let owner = cx.try_fn(f).and_then(|i| i.owner);
    owner.and_then(|d| cx.adt(d)).is_some_and(|a| {
        cx.scopes[a.module].is_std
            && (a.methods.get(velt_common::std_key!(any_value))).is_some_and(|m| m.def == f)
    })
}

/// The types the methods of class `d`, one of the program's, take and give, but for those that are
/// known per call or object: a value made dynamic there is one of the caller's.
fn signatures(cx: &Ctx, d: DefId) -> Vec<TyId> {
    let Some(a) = cx.adt(d).filter(|a| !cx.scopes[a.module].is_std) else {
        return vec![];
    };
    let mut out = vec![];
    for m in a.methods.values() {
        let Some(f) = cx.try_fn(m.def) else { continue };
        let types = f.params.iter().map(|p| p.ty).chain([f.ret]).chain(f.throws);
        out.extend(types.filter(|&t| !types::mentions_param(cx, t)));
    }
    out
}
