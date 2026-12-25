//! Which functions may reach module state (`super::check_locked_access`): the graph walks over
//! the [`Facts`] of every body.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Diagnostic;

use super::facts::AllFacts;
use super::Facts;
use crate::ctx::Ctx;
use crate::hir::{self, DefId};

/// Why a function may reach module state: the `let` or kept `const` it uses, or that it calls a
/// function value whose body is not known; with the next of the calls that lead there (`None`:
/// its own use), whose own `Reach` goes on from there ([`via`]). One step per function, not the
/// whole path, so a chain of N functions keeps N steps, not N² (#4046).
#[derive(Clone)]
pub(super) struct Reach {
    pub what: String,
    pub next: Option<DefId>,
}

/// The calls that lead from `d`, which `reach` holds, to the use of module state, in order:
/// the functions and initializers a diagnostic names (the node standing for any generator body,
/// `super::ANY_GENERATOR`, is not one).
pub(super) fn via(reach: &FxHashMap<DefId, Reach>, d: DefId) -> Vec<DefId> {
    let mut out = vec![];
    let mut at = reach.get(&d).and_then(|r| r.next);
    while let Some(n) = at {
        if n != super::ANY_GENERATOR {
            out.push(n);
        }
        at = reach.get(&n).and_then(|r| r.next);
    }
    out
}

/// Which functions may reach module state: those that use it, and those that may run one of
/// them (backwards along the edges, to a fixpoint).
pub(super) fn propagate(facts: &FxHashMap<DefId, Facts>) -> FxHashMap<DefId, Reach> {
    let mut reach: FxHashMap<DefId, Reach> = FxHashMap::default();
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let mut todo = vec![];
    // In `DefId` order, so a diagnostic names the same path on every run.
    let mut order: Vec<(&DefId, &Facts)> = facts.iter().collect();
    order.sort_by_key(|(d, _)| **d);
    for (&d, f) in order {
        for &e in &f.edges {
            callers.entry(e).or_default().push(d);
        }
        if let Some(what) = &f.direct {
            let r = Reach {
                what: what.clone(),
                next: None,
            };
            reach.insert(d, r);
            todo.push(d);
        }
    }
    while let Some(d) = todo.pop() {
        let what = reach[&d].what.clone();
        for &c in callers.get(&d).map(Vec::as_slice).unwrap_or(&[]) {
            super::count_work(1);
            if reach.contains_key(&c) {
                continue;
            }
            let what = what.clone();
            reach.insert(
                c,
                Reach {
                    what,
                    next: Some(d),
                },
            );
            todo.push(c);
        }
    }
    reach
}

/// Does none of the callbacks `withs`, the functions exported to C and those C calls run code that
/// uses module state? Only the bodies they reach are looked at. `false` when one is a function
/// value whose body is not known.
pub(super) fn none_reaches<'e>(
    cx: &Ctx,
    facts: &AllFacts,
    im: &crate::replaced_holders::implicit::Implicit,
    withs: impl Iterator<Item = &'e hir::Expr>,
) -> bool {
    let mut todo: Vec<DefId> = (cx.c_exports.iter().map(|e| e.def))
        .chain(cx.c_thunks.iter().map(|t| t.0))
        .chain(cx.any_thread_callbacks.iter().map(|c| c.0))
        .collect();
    for cb in withs {
        match &cb.kind {
            hir::ExprKind::Closure(d) | hir::ExprKind::FnRef(d, _) => todo.push(*d),
            _ => return false,
        }
    }
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut generators = false;
    while let Some(d) = todo.pop() {
        if !seen.insert(d) {
            continue;
        }
        let Some(f) = facts.get(cx, d) else { continue };
        super::count_work(f.edges.len());
        if f.direct.is_some() {
            return false;
        }
        todo.extend(&f.edges);
        for &t in &f.tys {
            todo.extend(im.hooks_reached(cx, t));
        }
        if f.resumes && !generators {
            generators = true;
            todo.extend(&im.generators);
        }
    }
    true
}

/// Of all `facts`, those of the code `from` may run, with what each body may run without a call added to
/// its edges: the hooks of the values it handles, and any generator's body where it resumes one.
pub(super) fn run_from(
    cx: &Ctx,
    (dispatch, im): (
        &super::locked_props::Dispatch,
        &crate::replaced_holders::implicit::Implicit,
    ),
    mut facts: AllFacts,
    mut from: Vec<DefId>,
) -> FxHashMap<DefId, Facts> {
    let mut out: FxHashMap<DefId, Facts> = FxHashMap::default();
    let mut slots: FxHashSet<(DefId, u32)> = FxHashSet::default();
    while let Some(d) = from.pop() {
        // A body that resumes a generator may run any generator's body: one edge to the node
        // standing for them all, which has one to each (#4046), not one to each from every body.
        if out.contains_key(&d) {
            continue;
        }
        let found = match d == super::ANY_GENERATOR {
            true => Some(Facts::any_generator(im.generators.clone())),
            false => facts.take(cx, d),
        };
        let Some(mut f) = found else { continue };
        let mut hooks: Vec<DefId> = vec![];
        for &t in &f.tys {
            hooks.extend(im.hooks_reached(cx, t));
        }
        if f.resumes {
            hooks.push(super::ANY_GENERATOR);
        }
        hooks.sort();
        hooks.dedup();
        f.edges.extend(hooks);
        super::count_work(f.edges.len());
        from.extend(&f.edges);
        for &(i, k) in &f.slots {
            if slots.insert((i, k)) {
                from.extend(dispatch.iface_methods(cx, i, k));
            }
        }
        out.insert(d, f);
    }
    out
}

/// Every module state variable the code from `todo` may reach (along the edges), so a
/// refused variable moves in one extra check however many a callback reaches (`script_locals`).
/// A call through a function value has no edges: the value comes from what the callback sees,
/// so when that code calls one, the variables of the closures and functions that the code
/// making the callback makes count too, and those of the code making that code, out to a named
/// function.
pub(super) fn vars_reached(facts: &FxHashMap<DefId, Facts>, mut todo: Vec<DefId>) -> Vec<DefId> {
    let (mut seen, mut vars) = (FxHashSet::default(), vec![]);
    // The bodies whose makers' values count: the callbacks, and the bodies that call a value.
    let (mut origins, mut values) = (todo.clone(), false);
    let (mut makers, mut up) = (None::<FxHashMap<DefId, Vec<DefId>>>, FxHashSet::default());
    loop {
        while let Some(d) = todo.pop() {
            let Some(f) = facts.get(&d).filter(|_| seen.insert(d)) else {
                continue;
            };
            vars.extend(&f.vars);
            todo.extend(&f.edges);
            if f.values {
                values = true;
                origins.push(d);
            }
        }
        if !values {
            return vars;
        }
        let makers = makers.get_or_insert_with(|| {
            let mut by: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
            for (&d, f) in facts {
                for &c in &f.made {
                    by.entry(c).or_default().push(d);
                }
            }
            by
        });
        while let Some(d) = origins.pop() {
            for &m in makers.get(&d).map(Vec::as_slice).unwrap_or(&[]) {
                if up.insert(m) {
                    todo.extend(&facts[&m].made);
                    origins.push(m);
                }
            }
        }
        if todo.is_empty() {
            return vars;
        }
    }
}

/// An `@export` function may run on a thread Velt didn't start (a C library's worker, a thread
/// C starts on it), which has no task to hand the module lock back at the end of a step: the
/// lock its first use of module state takes is never released, and the next use anywhere waits
/// for ever. So module state is not reachable from one, by the walk that refuses it in a `with`
/// callback.
pub(super) fn refuse_in_exports(cx: &mut Ctx, reach: &FxHashMap<DefId, Reach>) {
    refuse_in_c_thunks(cx, reach);
    let found: Vec<_> = (cx.c_exports.iter())
        .filter_map(|e| {
            Some((
                e.span,
                e.name.clone(),
                reach.get(&e.def)?.what.clone(),
                e.def,
            ))
        })
        .collect();
    for (span, name, what, d) in found {
        let path = via(reach, d);
        let what = match path.is_empty() {
            true => what,
            false => {
                let chain: Vec<String> = path.iter().map(|&f| super::node_name(cx, f)).collect();
                format!("{} (through {})", what, chain.join(" -> "))
            }
        };
        cx.error(
            Diagnostic::error(
                format!("the `@export` function `{name}` may use module state: it {what}"),
                span,
            )
            .with_note("C may call it on a thread Velt didn't start, which can't take the module lock and give it back: module-level `let`s and kept constants can't be used from it")
            .with_note("pass what it needs in its arguments (C keeps a `Ptr` for it), and return what it computes"),
        );
    }
}

/// A function converted to a C function pointer (`CFunction<F>`, #2187 step 5), and the closure
/// of a `NativeCallback` made with `thread: "any"`, may run on any thread, as an `@export` may:
/// module state is not reachable from them either.
fn refuse_in_c_thunks(cx: &mut Ctx, reach: &FxHashMap<DefId, Reach>) {
    let thunks = (cx.c_thunks.iter()).map(|&(d, s)| (d, s, false));
    let callbacks = (cx.any_thread_callbacks.iter()).map(|&(d, s)| (d, s, true));
    let all: Vec<_> = thunks.chain(callbacks).collect();
    let mut seen = rustc_hash::FxHashSet::default();
    let found: Vec<_> = (all.into_iter())
        .filter(|(d, _, _)| seen.insert(*d))
        .filter_map(|(d, span, callback)| Some((span, reach.get(&d)?.what.clone(), d, callback)))
        .collect();
    for (span, what, d, callback) in found {
        let path = via(reach, d);
        let what = match path.is_empty() {
            true => what,
            false => {
                let chain: Vec<String> = path.iter().map(|&f| super::node_name(cx, f)).collect();
                format!("{} (through {})", what, chain.join(" -> "))
            }
        };
        let (head, fix) = match callback {
            false => (
                "a function C calls through a pointer may not use module state",
                "pass what it needs through C (a `Ptr` C hands back), or use a `NativeCallback`, whose closure owns its state",
            ),
            true => (
                "a `NativeCallback` with `thread: \"any\"` may not use module state",
                "keep its state in what it captures (moved in, or `shared`), or let C's calls be queued to the program (`thread: \"auto\"`)",
            ),
        };
        cx.error(
            Diagnostic::error(format!("{head}: it {what}"), span)
            .with_note("C may call it on a thread Velt didn't start, which can't take the module lock and give it back: module-level `let`s and kept constants can't be used from it")
            .with_note(fix),
        );
    }
}
