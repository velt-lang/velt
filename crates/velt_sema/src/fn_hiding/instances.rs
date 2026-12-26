//! The concrete types a hide or a boxed function in a generic body stands for (`super::check`).
//!
//! A generic body is checked once, so a function hidden into a type mentioning its type
//! parameters (`source as () => T` in `watch<T>`) is hidden into each instantiation of that
//! type the program makes, and a function of such a type converted to a dynamic one is one of
//! each. They are found as `record_keys::check_instantiations` finds key types:
//! each function's open hide types are carried to the functions that call it, the closures and
//! methods that run it, substituted with the type arguments of each call, until they mention no
//! type parameter.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::dispatch::{Dispatch, Rounds};
use crate::hir::{Def, DefId, TyId, TyKind};
use crate::inst_sites::Uses;

/// Instantiations visited before giving up: every hide then stands for any of its arity.
const WORK_LIMIT: u64 = 1_000_000;

/// Open types one item may be carried as before it is given up on (`of`).
const OPEN_LIMIT: usize = 64;

/// Where the program's bodies instantiate definitions, the methods they dispatch to among them:
/// those `record_keys::check_instantiations` found, else found when first asked for, once for all
/// the questions of one check.
#[derive(Default)]
pub(crate) struct Sites(Option<Vec<(DefId, Uses)>>);

impl Sites {
    /// Those `uses` that were found when the program had `defs` definitions: none that were made
    /// since may be missing.
    pub(crate) fn found(cx: &Ctx, uses: Vec<(DefId, Uses)>, defs: usize) -> Self {
        Sites((cx.defs.len() == defs).then_some(uses))
    }

    fn get(&mut self, cx: &mut Ctx) -> &[(DefId, Uses)] {
        self.0.get_or_insert_with(|| {
            let mut uses = crate::inst_sites::collect(cx, false);
            let mut dispatch = Dispatch::default();
            for (_, u) in &mut uses {
                for (t, span) in u.types.clone() {
                    for (m, args) in dispatch.targets(cx, t) {
                        u.dyn_calls.push((m, args, span));
                    }
                }
            }
            uses
        })
    }
}

/// Per item (a type and the body it is made in, `Ctx::checking`), the concrete types its
/// instantiations make of it, or `None` when they can't all be followed (it then matches as its
/// type with its parameters standing for any type). Only those of types mentioning a type
/// parameter are computed.
pub(super) fn of(
    cx: &mut Ctx,
    sites: &mut Sites,
    items: &[(TyId, Option<DefId>)],
) -> Vec<Option<Vec<TyId>>> {
    let mut out: Vec<Option<Vec<TyId>>> = vec![Some(vec![]); items.len()];
    let uses = sites.get(cx);
    let units: FxHashSet<DefId> = uses.iter().map(|(d, _)| *d).collect();
    let mut needs: FxHashMap<DefId, Vec<(TyId, usize)>> = FxHashMap::default();
    for (k, &(ty, within)) in items.iter().enumerate() {
        match within {
            Some(g) if has_param(cx, ty) && units.contains(&g) => {
                needs.entry(g).or_default().push((ty, k));
            }
            _ => out[k] = None,
        }
    }
    let reads = (uses.iter().enumerate()).flat_map(|(i, (_, u))| u.reads().map(move |d| (i, d)));
    let mut rounds = Rounds::new(uses.len(), reads);
    // A method call through a type parameter (`inst_sites::ParamCall`) runs a method only known
    // per instantiation: an item reaching a method may be made so at types not followed.
    let param_calls = uses.iter().any(|(_, u)| !u.param_calls.is_empty());
    let is_method = |cx: &Ctx, d: DefId| matches!(cx.defs.get(d.0 as usize), Some(Some(Def::Fn(f))) if f.self_ty.is_some());
    let mut open = vec![0usize; items.len()];
    for (g, ns) in &needs {
        for &(_, k) in ns {
            open[k] += 1;
            if param_calls && is_method(cx, *g) {
                out[k] = None;
            }
        }
    }
    let mut work = 0u64;
    while let Some(i) = rounds.pop() {
        let (f, u) = &uses[i];
        let calls = (u.calls.iter().chain(&u.dyn_calls)).map(|(d, a, _)| (*d, a.clone()));
        let sites: Vec<(DefId, Vec<TyId>)> = calls
            .chain(u.closures.iter().map(|c| (*c, vec![])))
            .collect();
        let mut grew = false;
        for (d, args) in sites {
            let Some(ns) = needs.get(&d).cloned() else {
                continue;
            };
            for (t, k) in ns {
                // Given up on (`None`): its type stands for any of its arity anyway.
                let Some(v) = &mut out[k] else {
                    continue;
                };
                work += 1;
                let s = cx.subst(t, &args);
                if !has_param(cx, s) {
                    if !v.contains(&s) {
                        v.push(s);
                    }
                    continue;
                }
                let n = needs.entry(*f).or_default();
                if n.contains(&(s, k)) {
                    continue;
                }
                n.push((s, k));
                grew = true;
                open[k] += 1;
                // Types the carrying makes ever larger (a body mentioning its own type
                // wrapped, `{ value: T }`), or a method reached as above: given up on.
                if open[k] > OPEN_LIMIT || (param_calls && is_method(cx, *f)) {
                    out[k] = None;
                }
            }
        }
        if work > WORK_LIMIT {
            return vec![None; items.len()];
        }
        if grew {
            rounds.changed(*f);
        }
    }
    out
}

/// The types that types with type parameters are at the type arguments of calls, each made once:
/// many calls of a program give the same ones.
#[derive(Default)]
struct Made<'a> {
    args: FxHashMap<&'a [TyId], u32>,
    /// By the type and the number of the arguments: the type made, and does it still mention a
    /// type parameter?
    types: FxHashMap<(TyId, u32), (TyId, bool)>,
}

impl<'a> Made<'a> {
    /// The number of `args`, for [`Self::of`].
    fn args(&mut self, args: &'a [TyId]) -> u32 {
        let next = self.args.len() as u32;
        *self.args.entry(args).or_insert(next)
    }

    fn of(&mut self, cx: &mut Ctx, t: TyId, args: &[TyId], at: u32) -> (TyId, bool) {
        *self.types.entry((t, at)).or_insert_with(|| {
            crate::check_work::add_boxed_type();
            let s = match args {
                [] => t,
                _ => cx.subst(t, args),
            };
            (s, has_param(cx, s))
        })
    }
}

/// The concrete types the instantiations make of all of `items` together, and those as they are
/// whose instantiations can't all be followed (their parameters stand for any type then). A type
/// carried to a function for several items is carried on once, where [`of`] tells them apart.
/// `true` when one of the latter holds a type parameter's value ([`holds_param`]).
pub(super) fn of_all(
    cx: &mut Ctx,
    sites: &mut Sites,
    items: &[(TyId, Option<DefId>)],
) -> (FxHashSet<TyId>, bool) {
    let uses = sites.get(cx);
    let units: FxHashSet<DefId> = uses.iter().map(|(d, _)| *d).collect();
    let param_calls = uses.iter().any(|(_, u)| !u.param_calls.is_empty());
    // A method such a call may run at types not followed, as in `of`.
    let lost = |cx: &Ctx, d: DefId| {
        param_calls
            && matches!(cx.defs.get(d.0 as usize), Some(Some(Def::Fn(f))) if f.self_ty.is_some())
    };
    let mut out: FxHashSet<TyId> = FxHashSet::default();
    let mut open: FxHashSet<TyId> = FxHashSet::default();
    let mut needs: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    for &(t, within) in items {
        match within {
            _ if !has_param(cx, t) => drop(out.insert(t)),
            Some(g) if units.contains(&g) && !lost(cx, g) => needs.entry(g).or_default().push(t),
            _ => drop(open.insert(t)),
        }
    }
    let reads = (uses.iter().enumerate()).flat_map(|(i, (_, u))| u.reads().map(move |d| (i, d)));
    let mut rounds = Rounds::new(uses.len(), reads);
    // Per unit, how many of each callee's types its calls were carried already: a visit after the
    // first carries the new ones only.
    let mut carried: Vec<Vec<usize>> = vec![vec![]; uses.len()];
    let mut made = Made::default();
    let mut work = 0u64;
    while let Some(i) = rounds.pop() {
        let (f, u) = &uses[i];
        let calls = (u.calls.iter().chain(&u.dyn_calls)).map(|(d, a, _)| (*d, &a[..]));
        let mut grew = false;
        let calls = calls.chain(u.closures.iter().map(|c| (*c, &[][..])));
        for (k, (d, args)) in calls.enumerate() {
            let Some(ns) = needs.get(&d) else {
                continue;
            };
            let done = &mut carried[i];
            if done.len() <= k {
                done.resize(k + 1, 0);
            }
            let new = ns[done[k]..].to_vec();
            done[k] = ns.len();
            if new.is_empty() {
                continue;
            }
            let at = made.args(args);
            for t in new {
                work += 1;
                let (s, open_still) = made.of(cx, t, args, at);
                if !open_still {
                    out.insert(s);
                } else if !needs.get(f).is_some_and(|n| n.contains(&s)) {
                    let n = needs.entry(*f).or_default();
                    // Types the carrying makes ever larger, or a method reached as above.
                    if n.len() >= 4 * OPEN_LIMIT || lost(cx, *f) {
                        open.insert(s);
                    } else {
                        n.push(s);
                        grew = true;
                    }
                }
            }
        }
        if work > WORK_LIMIT {
            open.extend(items.iter().map(|(t, _)| *t).filter(|&t| has_param(cx, t)));
            break;
        }
        if grew {
            rounds.changed(*f);
        }
    }
    let unknown = open.iter().any(|&t| holds_param(cx, t));
    out.extend(open);
    (out, unknown)
}

/// The types that the program's calls and closures give type parameters, those that mention none.
pub(super) fn type_args(cx: &mut Ctx, sites: &mut Sites) -> Vec<TyId> {
    let mut out: FxHashSet<TyId> = FxHashSet::default();
    for (_, u) in sites.get(cx) {
        for (_, args, _) in u.calls.iter().chain(&u.dyn_calls) {
            out.extend(args.iter().filter(|a| !has_param(cx, **a)));
        }
    }
    out.into_iter().collect()
}

/// May a value of type `t` hold one of the type of a type parameter: `T`, `T[]`, `{ v: T }`, not
/// a function that takes or gives one (`(x: T) => void`), which `super::boxed` knows as such?
pub(super) fn holds_param(cx: &Ctx, t: TyId) -> bool {
    // Each type once: nested types share theirs (`[L, L]`, sixty levels deep).
    let mut seen = FxHashSet::default();
    let mut work = vec![t];
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t) {
            TyKind::Param(_) => return true,
            TyKind::FnPtr { .. } => {}
            k => work.extend(crate::types::children(k)),
        }
    }
    false
}

/// Does `t` mention a type parameter? (A type computed from one, `Op`, with concrete arguments
/// is concrete: `super::may_be_same` lets it stand for any type.)
pub(super) fn has_param(cx: &Ctx, t: TyId) -> bool {
    let mut found = false;
    cx.ty
        .visit(t, &mut |k| found |= matches!(k, TyKind::Param(_)));
    found
}
