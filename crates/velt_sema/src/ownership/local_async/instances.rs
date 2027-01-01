//! What a type that mentions type parameters is in the instantiations of the function that makes
//! it (`instances`): through the direct calls with type arguments (`Graph::insts`) and, for a
//! generic closure or an implementation's generic method, the calls through its interface
//! (`super::generic_closures`).

use std::borrow::Cow;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId, TyId, TyKind};

use super::graph::Graph;
use super::types;

/// A recursive call can grow a type forever before lowering prunes a guarded branch
/// (`instantiation_cycles`). Only bound expanding recursive substitutions. A chain
/// of callers and recursive calls which just forward or permute parameters have no limit.
pub(super) const RECURSIVE_LIMIT: usize = 16;

type Site = (DefId, Vec<TyId>);

/// The function whose instantiations resolve the type parameters a type in function `c` mentions:
/// the outermost function `c` is in, or the first generic closure on the way whose calls give its
/// instantiations (`generic_closures`): its own type parameters are what those calls give.
pub(super) fn instance_owner(cx: &Ctx, g: &Graph, c: DefId) -> DefId {
    let mut owner = c;
    let mut hops = 0;
    while let (Some(&p), true) = (g.parent.get(&owner), hops < g.parent.len()) {
        if g.dyn_calls.sites(cx, g, owner).is_some() {
            break;
        }
        owner = p;
        hops += 1;
    }
    owner
}

/// The types closure literal `c` (of type `ty`) has in the instantiations of the generic
/// function that creates it: `(value: T) => void` in `withResolvers<T>` is `(value: Job) =>
/// void` where the program calls `withResolvers<Job>()`. Generic parameters of callers that
/// are generic themselves are followed to their own callers; where that gives no answer,
/// the generic type itself, whose parameters match anything; a generic library function
/// the program never calls gives none.
pub(super) fn instances(cx: &mut Ctx, g: &Graph, c: DefId, ty: TyId) -> Vec<TyId> {
    if !types::mentions_param(cx, ty) {
        return vec![ty];
    }
    let owner = instance_owner(cx, g, c);
    let mut out = vec![];
    let mut work = vec![(owner, ty, 0, 0)];
    let mut path = vec![];
    let mut expanded = FxHashMap::<DefId, usize>::default();
    // A function that calls itself, or is reached on two ways, with the same type gives the same.
    let mut seen = FxHashSet::default();
    seen.insert((owner, ty));
    while let Some((f, t, depth, growth)) = work.pop() {
        path.truncate(depth);
        path.push((f, growth));
        // A method of an object type that goes into `any` or is converted: a dynamic call may
        // reach it with any type arguments, whatever its calls by name give (#2860).
        let escaped_self = matches!(&cx.defs[f.0 as usize], Some(Def::Fn(fd))
            if fd.self_ty.is_some_and(|s| matches!(cx.ty.kind(s), TyKind::Adt(d, _) if g.dyn_calls.type_escaped(*d))));
        // A class method's class type parameters are what each object of the class is made
        // with (`class_insts`: `new`, and each subclass's `extends`), however the method is
        // reached: by name, by dispatch, or through `any` (#2952). Not a struct's or an object
        // type's: a conversion from `any` makes those (`JSON.parse(t) as Envelope<K>`) with no
        // `new`.
        let class = match method_class(cx, f) {
            Some((class, own))
                if !types::mentions_param_from(cx, t, own)
                    && cx
                        .adt(class)
                        .is_some_and(|a| a.kind == crate::hir::AdtKind::Class) =>
            {
                class_insts(cx, g, class)
            }
            _ => None,
        };
        // (A class that escaped still has no object but what a `new` made: its own type parameters
        // are known, where one is seen. Kept generic, a value of type `In` given to
        // `Action<In>.run` would carry any closure.)
        if class.is_none() && escaped_self {
            out.push(t);
            continue;
        }
        let Some(sites) = class.map(Cow::Owned).or_else(|| calls(cx, g, f)) else {
            out.push(t);
            continue;
        };
        for (caller, targs) in sites.iter() {
            let s = cx.subst(t, targs);
            if !types::mentions_param(cx, s) {
                out.push(s);
                continue;
            }
            let owner = instance_owner(cx, g, *caller);
            if !seen.insert((owner, s)) {
                continue;
            }
            // Count a substitution only where it closes a cycle on which a
            // parameter was wrapped. In particular, a recursive call swapping
            // T and U can have any number of ordinary callers supplying T[].
            let wraps = targs.iter().any(|a| {
                !matches!(cx.ty.kind(*a), TyKind::Param(_)) && types::mentions_param(cx, *a)
            });
            let next = growth + usize::from(wraps);
            if next != 0
                && path
                    .iter()
                    .rev()
                    .find(|(d, _)| *d == owner)
                    .is_some_and(|(_, prev)| *prev != next)
            {
                // Growing calls can fork. Bound the distinct results across branches.
                let count = expanded.entry(owner).or_default();
                if *count == RECURSIVE_LIMIT {
                    g.recursive_limit.set(Some(owner));
                    out.push(t);
                    break;
                }
                *count += 1;
            }
            work.push((owner, s, depth + 1, next));
        }
    }
    out.sort_unstable_by_key(|t| t.0);
    out.dedup();
    out
}

/// No sites means the function is unused. `None` means its callers are unknown.
fn calls<'a>(cx: &Ctx, g: &'a Graph, f: DefId) -> Option<Cow<'a, [Site]>> {
    let direct = g.insts.get(&f).map(Vec::as_slice).unwrap_or_default();
    // A generic closure's, or an implementation's generic method's, calls through its
    // interface (`generic_closures`), next to any direct ones.
    if let Some(s) = g.dyn_calls.sites(cx, g, f) {
        // Called only through its interface, and never: no instantiation.
        if direct.is_empty() {
            return Some(Cow::Owned(s));
        }
        if !s.is_empty() {
            let mut sites = direct.to_vec();
            sites.extend(s);
            return Some(Cow::Owned(sites));
        }
    }
    if !direct.is_empty() {
        return Some(Cow::Borrowed(direct));
    }
    // A generic library function that the program never calls directly
    // makes no such closure (its methods are called with their type arguments too). Nor
    // does a generic function declared in the program that nothing calls directly or holds
    // as a value (`computed`'s implementation where only its overloads are called, and they
    // are not). Never a method or a closure: a method may be called through dispatch, and a
    // generic closure through its generic function type (the wrapper behind `relay#value`
    // where `const mk = relay; mk<Job>(…)`), which name no type arguments here.
    let library = cx.try_fn(f).is_some_and(|i| cx.scopes[i.module].is_library);
    // Only where `f` has type parameters of its own: a closure literal placed at several
    // sites (a struct field's default) may have its type from a generic one and `f` from
    // another, which names no type parameters.
    let free = matches!(&cx.defs[f.0 as usize], Some(Def::Fn(fd)) if fd.self_ty.is_none() && fd.generics > 0)
        && cx.try_fn(f).is_some_and(|i| i.kind == FnKind::Free);
    // A method no dispatched call can reach (an object type's, not a class's or an
    // implementation's) is called by name only, with its type arguments (#2860: the adapter
    // method behind a generic method of an object type, `AsyncEngine.read<T>`).
    // Nor one whose object type goes into `any` or is converted, where a dynamic call may
    // reach it with any type arguments.
    let by_name = matches!(&cx.defs[f.0 as usize], Some(Def::Fn(fd)) if fd.generics > 0
                && fd.self_ty.is_some_and(|t| !matches!(cx.ty.kind(t), TyKind::Adt(d, _) if g.dyn_calls.type_escaped(*d))))
        && cx.try_fn(f).is_some_and(|i| i.kind == FnKind::Method)
        && g.dispatched.binary_search_by_key(&f.0, |d| d.0).is_err();
    let free = free || by_name;
    (library || (free && !g.held.referenced.contains(&f))).then_some(Cow::Borrowed(direct))
}

/// The class of method `m`, with the number of its type parameters (the method's own come after).
pub(super) fn method_class(cx: &Ctx, m: DefId) -> Option<(DefId, u32)> {
    let Some(Def::Fn(f)) = &cx.defs[m.0 as usize] else {
        return None;
    };
    match cx.ty.kind(f.self_ty?) {
        TyKind::Adt(class, args) => Some((*class, args.len() as u32)),
        _ => None,
    }
}

/// Every instantiation of `class`, with the function it is made in: the type arguments of each
/// `new` (or literal) of it, and of each subclass's `extends` (`class NumQueue extends
/// AsyncQueue<number>`), followed through the subclass's own instantiations where that names the
/// subclass's type parameters. `None` where none is seen (its objects come from somewhere the graph
/// doesn't show).
pub(super) fn class_insts(cx: &mut Ctx, g: &Graph, class: DefId) -> Option<Vec<Site>> {
    // Resolve a subclass before substituting its arguments into its base's. An unknown
    // branch still makes the result unknown, however deep the inheritance tree.
    enum Step {
        Visit(DefId, Option<Vec<TyId>>),
        Apply(usize, Vec<TyId>),
    }
    let mut out: Vec<Site> = vec![];
    let mut work = vec![Step::Visit(class, None)];
    let mut seen = FxHashSet::default();
    while let Some(step) = work.pop() {
        match step {
            Step::Visit(d, base_args) => {
                if !seen.insert(d) {
                    return None;
                }
                if let Some(args) = base_args {
                    work.push(Step::Apply(out.len(), args));
                }
                out.extend(g.news.get(&d).into_iter().flatten().cloned());
                for (sub, base) in types::direct_subclasses(cx, d) {
                    let TyKind::Adt(_, args) = cx.ty.kind(base).clone() else {
                        continue;
                    };
                    if args.iter().any(|t| types::mentions_param(cx, *t)) {
                        work.push(Step::Visit(sub, Some(args)));
                    } else {
                        out.push((sub, args));
                    }
                }
            }
            Step::Apply(start, args) => {
                if out.len() == start {
                    return None;
                }
                for (_, site) in &mut out[start..] {
                    *site = args.iter().map(|t| cx.subst(*t, site)).collect();
                }
            }
        }
    }
    (!out.is_empty()).then_some(out)
}
