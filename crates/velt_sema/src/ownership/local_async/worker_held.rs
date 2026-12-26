//! Closures the program keeps where code installed on the workers may find them (#5423): in a
//! field, an array, a map or a module variable (`listeners.push((v) => { last = v; })`), or
//! captured by one kept there. Installing a value copies what it reaches and the program's
//! module state for each worker, those closures and what they captured with them, so a change
//! one makes to what it captured is made to a worker's copy, unseen by the function whose
//! variable it is. [`super::callbacks`] finds, by the types a value holds, the kept closures that
//! assign a variable; this finds the rest: those only module state holds, and changes to a
//! captured object (`(v) => log.push(v)`).
//!
//! A kept closure is checked when the code on the workers may run it (`worker_writes::
//! isolate_from`: a call through a function value may run every function of its type that is
//! used as a value and may get to a worker: `super::holds`). A variable is left out when only code on the workers makes it.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, LocalId};
use crate::ownership::local_closures::walk::{self, Visit};

use super::callbacks::assigned_captures;
use super::graph::{Graph, CROSSES, STORED};
use super::holds::Holds;
use super::labels::share_fix;
use super::targets::Literals;
use super::worker_roots::app_props;
use super::worker_uses::Uses;
use super::worker_writes::{isolate_from, Isolate};
use super::Crossing;

/// The program's closures kept in the heap or in module state, which no error names yet
/// (`reported`), when `installs` says something is installed: candidates, until
/// [`check_held`].
pub(super) fn held(
    cx: &Ctx,
    g: &Graph,
    flags: &[u8],
    reported: &FxHashSet<DefId>,
) -> Vec<Crossing> {
    let installs = cx.crossing_callbacks.iter().filter(|x| x.installed);
    let mut installs = installs
        .map(|x| x.at)
        .chain(cx.value_installs.iter().filter(|x| x.object).map(|x| x.at));
    let Some(at) = installs.next() else {
        return vec![];
    };
    let mut seen = vec![false; g.nodes.len()];
    let mut work: Vec<usize> = (0..g.nodes.len())
        .filter(|&n| flags[n] & STORED != 0)
        .collect();
    while let Some(n) = work.pop() {
        if std::mem::replace(&mut seen[n], true) {
            continue;
        }
        work.extend(g.srcs[n].iter().map(|(m, _)| *m));
        work.extend(g.captures.get(&n).into_iter().flatten());
    }
    let mut out = vec![];
    for (n, node) in g.nodes.iter().enumerate() {
        let super::graph::Node::Lit(c) = *node else {
            continue;
        };
        // One of a `workers.perWorker` module, or of a package, may differ by worker, as its
        // module's variables may.
        if !app_props(cx, c) || reported.contains(&c) {
            continue;
        }
        // What crosses is checked as a crossing, but not what a generator assigns: nothing lists
        // it but its body, which `check_held` reads.
        let crosses = flags[n] & CROSSES != 0;
        let generator = matches!(&cx.defs[c.0 as usize], Some(Def::Fn(f)) if f.is_generator);
        if crosses && !generator || !crosses && !seen[n] {
            continue;
        }
        out.push(Crossing::kept(c, at));
    }
    out
}

impl Crossing {
    /// Closure `closure`, kept where the code installed at `at` may find it.
    pub(super) fn kept(closure: DefId, at: Span) -> Crossing {
        Crossing {
            closure,
            at,
            label: "what the workers run is installed here, and may call it".to_string(),
            made_dyn: None,
            given: None,
            installed: true,
            held: Some(vec![]),
        }
    }
}

/// Keeps in `list` the kept closures the workers' code may run, with the captures that are the
/// workers' own (`Crossing::held`), and reports those that assign a variable they captured. `roots`: what the
/// workers start with. Gives what the program runs itself, when it was asked.
pub(super) fn check_held(
    cx: &mut Ctx,
    list: &mut Vec<Crossing>,
    (isolate, roots): (&Isolate, &[DefId]),
    holds: &Holds,
    (lits, uses): (&Literals, &Uses),
) -> Option<FxHashSet<DefId>> {
    let ran: FxHashSet<DefId> = isolate.fns.iter().copied().collect();
    list.retain(|x| x.held.is_none() || ran.contains(&x.closure));
    if list.iter().all(|x| x.held.is_none()) {
        return None;
    }
    let parents = holds.parents();
    let app = run_by_program(cx, isolate, roots, (lits, uses));
    // The closures made outside the workers' code that they may find.
    let mut elsewhere: FxHashSet<DefId> = FxHashSet::default();
    for x in list.iter().filter(|x| x.held.is_some()) {
        let mut k = Some(x.closure);
        while let Some(d) = k.filter(|d| parents.contains_key(d)) {
            if holds.on_worker(cx, d) {
                elsewhere.insert(d);
            }
            k = parents.get(&d).copied();
        }
    }
    let mut assigned = vec![];
    for x in list.iter_mut() {
        let (Some(own), Some(Def::Fn(f))) = (&mut x.held, &cx.defs[x.closure.0 as usize]) else {
            continue;
        };
        let mut known: FxHashSet<LocalId> = FxHashSet::default();
        for c in &f.captures {
            let Some((made_in, through)) = declared_in(cx, parents, x.closure, c.inner) else {
                continue;
            };
            // A function both run has a variable for each call: the workers have one of `main`'s
            // only when a closure that captured it gets to them.
            let theirs = |k: &DefId| elsewhere.contains(k);
            // An error names the change where a closure around this one captures the variable.
            let name = &f.body.locals[c.inner.0 as usize].name;
            let named = |k: &DefId| match cx.def_spans.get(k.0 as usize) {
                Some(&at) => cx.reported_captures.contains(&(name.clone(), at)),
                None => false,
            };
            if through.iter().any(named) {
                known.insert(c.inner);
            }
            if ran.contains(&made_in) && (!app.contains(&made_in) || !through.iter().any(theirs)) {
                own.push(c.inner);
            }
        }
        // A generator's information has no list of what it assigns: its body says it.
        let mutated: Vec<(String, Span)> = match f.is_generator {
            true => (assigned_captures(cx, f, false).into_iter())
                .map(|(l, at)| (f.body.locals[l.0 as usize].name.clone(), at))
                .collect(),
            false => cx.fn_info(x.closure).mutated_captures.clone(),
        };
        for (name, at) in &mutated {
            let cap = (f.captures.iter())
                .map(|c| (c.inner, &f.body.locals[c.inner.0 as usize]))
                .find(|(_, l)| &l.name == name);
            if let Some((_, l)) = cap.filter(|(i, _)| !own.contains(i) && !known.contains(i)) {
                let what = if f.is_async {
                    "async closure"
                } else {
                    "closure"
                };
                assigned.push((name.clone(), l.ty, *at, what, f.span, x.at, x.label.clone()));
            }
        }
    }
    for (name, ty, at, what, closure, installed, label) in assigned {
        if cx.reported_mutations.contains(&(name.clone(), at)) {
            continue;
        }
        cx.reported_mutations.push((name.clone(), at));
        cx.reported_captures.push((name.clone(), closure));
        let fix = share_fix(cx, &name, ty);
        let d = Diagnostic::error(
            format!(
                "this {what} changes captured `{name}`, but each worker runs its own copy of it"
            ),
            at,
        )
        .with_label(installed, label)
        .with_note(format!(
            "a change one worker makes would not be seen on the others: {fix}"
        ));
        cx.error(d);
    }
    Some(app)
}

/// What the program runs itself: every function the workers' code (`isolate`, from `roots`) doesn't,
/// and what those run.
pub(super) fn run_by_program(
    cx: &mut Ctx,
    isolate: &Isolate,
    roots: &[DefId],
    (lits, uses): (&Literals, &Uses),
) -> FxHashSet<DefId> {
    let ran: FxHashSet<DefId> = isolate.fns.iter().copied().collect();
    let stop: FxHashSet<DefId> = roots.iter().copied().collect();
    let rest: Vec<DefId> = (cx.unit_fns().into_iter())
        .filter(|d| !ran.contains(d))
        .filter(|d| !cx.modules[cx.fn_info(*d).module].is_std)
        .collect();
    let app = isolate_from(cx, lits, uses, rest.into_iter(), &stop, None);
    app.fns.into_iter().collect()
}

/// The function whose body makes each closure.
pub(super) fn parents(cx: &Ctx) -> FxHashMap<DefId, DefId> {
    struct Made(Vec<DefId>);
    impl Visit for Made {
        fn expr(&mut self, e: &Expr) {
            if let E::Closure(k) = e.kind {
                self.0.push(k);
            }
        }
    }
    let mut out = FxHashMap::default();
    for d in cx.unit_fns() {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let mut made = Made(vec![]);
            walk::block(&f.body.block, &mut made);
            out.extend(made.0.into_iter().map(|k| (k, d)));
        }
    }
    out
}

/// The function that declares the variable capture `l` of closure `c` stands for, and the closures
/// that capture it down to `c`.
fn declared_in(
    cx: &Ctx,
    parents: &FxHashMap<DefId, DefId>,
    mut c: DefId,
    mut l: LocalId,
) -> Option<(DefId, Vec<DefId>)> {
    let mut through = vec![];
    for _ in 0..64 {
        let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
            return None;
        };
        match f.captures.iter().find(|k| k.inner == l) {
            Some(k) => {
                through.push(c);
                (c, l) = (*parents.get(&c)?, k.outer);
            }
            None => return Some((c, through)),
        }
    }
    None
}
