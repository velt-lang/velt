//! The classes of which an object may be in a dynamic value, as far as the types tell: what
//! `x.constructor` of an `any` may give (`crate::static_tables`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, Expr, ExprKind, TyId, TyKind};

use crate::ownership::local_closures::walk::{self, Visit};

use super::graph::{self, Graph, Why};
use super::instances::class_insts;
use super::{instances, types};

/// Which classes an object in a dynamic value may be of, as far as the code made so far tells, for
/// those whose objects don't answer for their static members (`crate::static_tables`); `None`: any.
pub(crate) fn dynamic_classes(cx: &mut Ctx) -> Option<FxHashSet<DefId>> {
    made_with(cx).held.map(|h| h.classes)
}

/// What the program makes of its generic code and its dynamic values.
pub(crate) struct MadeWith {
    graph: Graph,
    /// What may be in a dynamic value; `None`: anything.
    pub(crate) held: Option<Held>,
}

/// What may be in a dynamic value of the program.
pub(crate) struct Held {
    /// See [`dynamic_classes`].
    pub(crate) classes: FxHashSet<DefId>,
    /// A function, also as a member of an object.
    pub(crate) functions: bool,
    /// The classes are all there may be: each generic one is told what the program makes it with.
    told: bool,
}

impl Held {
    /// The classes, where they are all there may be.
    pub(super) fn all(self) -> Option<FxHashSet<DefId>> {
        self.told.then_some(self.classes)
    }
}

/// [`MadeWith`] of the program, from a graph of its code made for it.
pub(crate) fn made_with(cx: &mut Ctx) -> MadeWith {
    crate::body::lazy_std::prepare_walk(cx);
    let told = cx.diags.len();
    let mut graph = graph::build(cx);
    let below = types::subclass_map(cx);
    graph::finish_fn_fields(cx, &mut graph, &below);
    let held = in_dynamic_values(cx, &graph, &below).filter(|h| h.told);
    // Types that can't be for some type argument, which no code of the program has.
    cx.diags.truncate(told);
    MadeWith { graph, held }
}

impl MadeWith {
    /// The types that `t`, written in the function or the field initializers `d`, is where the
    /// program calls that function or makes that object: `t` itself where a call doesn't tell, none
    /// in code the program never calls.
    pub(crate) fn types_in(&self, cx: &mut Ctx, d: DefId, t: TyId) -> Vec<TyId> {
        if !types::mentions_param(cx, t) {
            return vec![t];
        }
        if let Some(Def::Fn(_)) = &cx.defs[d.0 as usize] {
            return instances(cx, &self.graph, d, t);
        }
        let Some(sites) = class_insts(cx, &self.graph, d) else {
            return vec![t];
        };
        let mut out = vec![];
        for (maker, args) in sites {
            let t = cx.subst(t, &args);
            out.extend(instances(cx, &self.graph, maker, t));
        }
        out
    }
}

/// The classes of [`in_dynamic_values`].
pub(super) fn classes(
    cx: &mut Ctx,
    g: &Graph,
    below: &FxHashMap<DefId, Vec<DefId>>,
) -> Option<FxHashSet<DefId>> {
    in_dynamic_values(cx, g, below).map(|h| h.classes)
}

/// The classes of which an object may be in a dynamic value: made one, held in one, or taken or
/// given by a function or a method called on one. `None` where any may be: a value of a type
/// parameter no call tells is made dynamic.
pub(super) fn in_dynamic_values(
    cx: &mut Ctx,
    g: &Graph,
    below: &FxHashMap<DefId, Vec<DefId>>,
) -> Option<Held> {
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
    let (mut ifaces, mut made) = (FxHashSet::default(), FxHashSet::default());
    let mut told = true;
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
        // Those an object may be of by another type, which doesn't say what it is made with: one below
        // its class, or one that implements its interface.
        let mut unsaid: Vec<DefId> = vec![];
        for t in seen.keys() {
            match cx.ty.kind(*t) {
                TyKind::Adt(d, args) => {
                    work.extend(args);
                    classes.push(*d);
                    unsaid.extend(below.get(d).into_iter().flatten());
                }
                TyKind::Dyn(i, args) if ifaces.insert(*i) => {
                    work.extend(args);
                    let impls = (cx.impls.iter()).filter(|m| m.iface == *i && cx.has_impl(m));
                    unsaid.extend(impls.filter_map(|m| match cx.ty.kind(m.ty) {
                        TyKind::Adt(d, _) => Some(*d),
                        _ => None,
                    }));
                }
                TyKind::Dyn(_, args) => work.extend(args),
                _ => {}
            }
        }
        unsaid.sort_unstable();
        unsaid.retain(|d| made.insert(*d));
        for d in unsaid {
            told &= made_with_types(cx, g, (d, below), &mut work);
            classes.push(d);
        }
        for d in classes {
            if out.insert(d) {
                work.extend(signatures(cx, d));
            }
        }
        work.retain(|t| !seen_types.contains(t));
    }
    Some(Held {
        classes: out,
        functions: !fns.is_empty(),
        told,
    })
}

/// Adds to `out` the type arguments the program makes objects of class `d`, or of one below it, with,
/// if it is generic: an object that is seen by another type holds values of them. No where a call
/// doesn't tell one.
fn made_with_types(
    cx: &mut Ctx,
    g: &Graph,
    (d, below): (DefId, &FxHashMap<DefId, Vec<DefId>>),
    out: &mut Vec<TyId>,
) -> bool {
    let Some(sites) = class_insts(cx, g, d) else {
        // Nothing makes one, or some class below isn't told.
        let mut all = below.get(&d).into_iter().flatten().chain([&d]);
        return !all.any(|c| g.news.get(c).is_some_and(|n| !n.is_empty()));
    };
    let mut told = true;
    for (maker, args) in sites {
        for t in args {
            for t in instances(cx, g, maker, t) {
                told &= !types::mentions_param(cx, t);
                out.push(t);
            }
        }
    }
    told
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
