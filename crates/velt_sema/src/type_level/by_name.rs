//! The deferred types of the methods a dynamic value runs by name (#943). No call, no vtable slot
//! names those: `const c: any = new Cell<number>(); c.item` runs `Cell.item` at `number`, and
//! lowering needs what the method's deferred types become there. So in a program that reads
//! members of a dynamic value ([`members_by_name`]) every generic class type it makes of concrete
//! arguments is looked at once: what its methods need ([`super::instances`] found that) is
//! reduced at those arguments.
//!
//! Which of these types a dynamic value ever holds isn't asked, so nothing here is an error: where
//! something a method needs can't be evaluated, all it asked for is forgotten, and lowering says so
//! if the program's code has that method after all.

use rustc_hash::{FxHashMap, FxHashSet};

use super::instances::{at, has_params, ops_in, Needs};
use crate::ctx::Ctx;
use crate::dispatch::{instantiate, Rounds, Target};
use crate::generated::demand::depth;
use crate::glue_reach::{members_by_name, Reach};
use crate::hir::{DefId, TyId, TyKind};
use crate::inst_sites::{carry_guard, Uses};
use crate::types::{collect_params, contents};

/// How many class types are looked at, and how deep one may nest: a method may name an ever larger
/// one of its class (`next(): Cell<T[]> | null`).
const MAX_TYPES: usize = 20_000;
const MAX_DEPTH: u32 = 32;

/// How deeply a type a function has from its callees may nest the function's type parameters, and how
/// many types a function has: one may call itself at an ever larger type argument (behind a test that
/// it is a primitive, where that is no error).
const MAX_CARRIED_DEPTH: u32 = 8;
const MAX_CARRIED: usize = 256;

/// Reduces what the methods run by name need (module docs). `needs`: the deferred types of each
/// unit of `uses`.
pub(super) fn reach(cx: &mut Ctx, uses: &[(DefId, Uses)], needs: &Needs) {
    if needs.is_empty() || !members_by_name(cx) {
        return;
    }
    let mut methods = Reach::default();
    let leads = leading(cx, uses, needs, &mut methods);
    let mut types = Types::default();
    let named = carry(cx, uses, &leads, &mut types);
    if types.found.is_empty() {
        return;
    }
    cx.reduce_or_forget(|cx| {
        let mut run = Run::default();
        let mut next = 0;
        while let Some(&t) = types.found.get(next).filter(|_| next < MAX_TYPES) {
            velt_common::give_up::point();
            next += 1;
            let TyKind::Adt(d, args) = cx.ty.kind(t).clone() else {
                continue;
            };
            for (m, args) in methods.every(cx, d, &args) {
                if !leads.contains(&m) || !run.seen.insert((m, args.clone())) {
                    continue;
                }
                for &t in named.get(&m).into_iter().flatten() {
                    if let Some(t) = instantiate(cx, t, &args) {
                        types.add(cx, t, &leads);
                    }
                }
                run.method(cx, needs, m, &args);
            }
        }
        run.failed
    });
}

/// The units and generic classes that lead to a deferred type: a unit that needs one, instantiates
/// or makes one that leads to it, or names such a class; a class one of whose methods does.
fn leading(
    cx: &mut Ctx,
    uses: &[(DefId, Uses)],
    needs: &Needs,
    methods: &mut Reach,
) -> FxHashSet<DefId> {
    let mut readers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let mut classes: FxHashSet<DefId> = FxHashSet::default();
    for (f, u) in uses {
        for d in u.reads() {
            readers.entry(d).or_default().push(*f);
        }
        let mut walked = FxHashSet::default();
        for (t, _) in u.types() {
            each_class(cx, *t, &mut walked, &mut |_, d| {
                classes.insert(d);
                readers.entry(d).or_default().push(*f);
            });
        }
    }
    for &d in &classes {
        let n = cx.adt(d).map_or(0, |a| a.generics.names.len() as u32);
        let own: Vec<TyId> = (0..n).map(|k| cx.ty.param(k)).collect();
        for (m, _) in methods.every(cx, d, &own) {
            readers.entry(m).or_default().push(d);
        }
    }
    let mut out: FxHashSet<DefId> = needs.keys().copied().collect();
    let mut work: Vec<DefId> = out.iter().copied().collect();
    while let Some(d) = work.pop() {
        for &r in readers.get(&d).into_iter().flatten() {
            if out.insert(r) {
                work.push(r);
            }
        }
    }
    out
}

/// The generic class types (of `leads`) each unit names, in terms of its type parameters: its own
/// and those of what it instantiates. Those without one go to `types`.
fn carry(
    cx: &mut Ctx,
    uses: &[(DefId, Uses)],
    leads: &FxHashSet<DefId>,
    types: &mut Types,
) -> FxHashMap<DefId, Vec<TyId>> {
    let units: Vec<&(DefId, Uses)> = uses.iter().filter(|(f, _)| leads.contains(f)).collect();
    let reads = (units.iter().enumerate()).flat_map(|(i, (_, u))| {
        let led = u.reads().filter(|d| leads.contains(d));
        led.map(move |d| (i, d))
    });
    let mut rounds = Rounds::new(units.len(), reads);
    let mut named: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    let mut depths: FxHashMap<TyId, u32> = FxHashMap::default();
    while let Some(i) = rounds.pop() {
        velt_common::give_up::point();
        let (f, u) = units[i];
        let mut found: Vec<TyId> = vec![];
        let mut walked = FxHashSet::default();
        for (t, _) in u.types() {
            each_class(cx, *t, &mut walked, &mut |t, d| {
                found.extend(leads.contains(&d).then_some(t))
            });
        }
        let written = found.len();
        for ((d, args, _), _) in u.calls() {
            for &t in named.get(d).into_iter().flatten() {
                found.push(cx.subst(t, args));
            }
        }
        for c in &u.closures {
            found.extend(named.get(c).into_iter().flatten().copied());
        }
        for (m, args, _) in &u.dyn_calls {
            for &t in named.get(m).into_iter().flatten() {
                found.extend(instantiate(cx, t, args));
            }
        }
        let mut grew = false;
        for (n, t) in found.into_iter().enumerate() {
            if !has_params(cx, t) {
                types.add(cx, t, leads);
                continue;
            }
            if n >= written && depth(cx, t, &mut depths) > MAX_CARRIED_DEPTH {
                continue;
            }
            let own = named.entry(*f).or_default();
            if own.len() < MAX_CARRIED && !own.contains(&t) {
                own.push(t);
                grew = true;
            }
        }
        if grew {
            rounds.changed(*f);
        }
    }
    named
}

/// Calls `f` with each generic class or struct type `t` names, and its definition. Not with what a type of
/// `walked` names: each type is looked at once, not once per way to it (a tuple of two of a tuple of two
/// of…).
fn each_class(cx: &Ctx, t: TyId, walked: &mut FxHashSet<TyId>, f: &mut dyn FnMut(TyId, DefId)) {
    if !walked.insert(t) {
        return;
    }
    let kind = cx.ty.kind(t);
    if let TyKind::Adt(d, args) = kind {
        if !args.is_empty() {
            f(t, *d);
        }
    }
    for c in contents(kind) {
        each_class(cx, c, walked, f);
    }
}

/// The class types without type parameters, each once.
#[derive(Default)]
struct Types {
    found: Vec<TyId>,
    /// The types looked at.
    walked: FxHashSet<TyId>,
    /// How deep types nest ([`nesting`]).
    depths: FxHashMap<TyId, u32>,
}

impl Types {
    /// Adds the classes of `leads` that `t` names.
    fn add(&mut self, cx: &Ctx, t: TyId, leads: &FxHashSet<DefId>) {
        if self.walked.contains(&t) || nesting(cx, t, &mut self.depths) >= MAX_DEPTH {
            return;
        }
        let found = &mut self.found;
        each_class(cx, t, &mut self.walked, &mut |t, d| {
            found.extend(leads.contains(&d).then_some(t))
        });
    }
}

/// How many types `t` nests in each other (0: it names none). `known`: those asked about before.
fn nesting(cx: &Ctx, t: TyId, known: &mut FxHashMap<TyId, u32>) -> u32 {
    if let Some(&n) = known.get(&t) {
        return n;
    }
    let within = contents(cx.ty.kind(t)).into_iter();
    let n = within.map(|c| nesting(cx, c, known) + 1).max().unwrap_or(0);
    known.insert(t, n);
    n
}

/// The methods looked at, and what they asked for.
#[derive(Default)]
struct Run {
    seen: FxHashSet<Target>,
    /// Those a method asked for that needs one that can't be evaluated.
    failed: Vec<TyId>,
}

impl Run {
    /// Reduces what method `m` needs at `args`, and what the types those become hold.
    fn method(&mut self, cx: &mut Ctx, needs: &Needs, m: DefId, args: &[TyId]) {
        let mut asked: FxHashSet<TyId> = FxHashSet::default();
        let mut walked = FxHashSet::default();
        let mut work: Vec<TyId> = vec![];
        for (k, guard, _) in needs.get(&m).into_iter().flatten() {
            let mut ps = vec![];
            collect_params(&cx.ty, *k, &mut ps);
            // (A type parameter of its own: only a generic call says what it is.)
            let known = ps.iter().all(|p| (*p as usize) < args.len());
            if known && carry_guard(cx, *guard, args, 0).is_some() {
                work.push(at(cx, *k, args));
            }
        }
        let mut fails = false;
        while let Some(k) = work.pop() {
            if !asked.insert(k) {
                continue;
            }
            let Some(r) = cx.reduces(k) else {
                fails = true;
                continue;
            };
            ops_in(cx, r, &mut walked, &mut work);
        }
        if fails {
            self.failed.extend(asked);
        }
    }
}
