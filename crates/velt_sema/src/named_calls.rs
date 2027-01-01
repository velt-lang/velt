//! The methods a dynamic value runs by name, each once for a program. No call, no vtable slot names
//! those (`const c: any = new Cell<number>(); c.item` runs `Cell.item` at `number`), so a check
//! that carries what a generic definition needs to where it is instantiated misses them. In a
//! program that reads members of a dynamic value ([`members_by_name`]) [`NamedCalls`] looks at
//! every generic class type it makes of concrete arguments, and gives the methods of it that need
//! something.
//!
//! Which of these types a dynamic value ever holds isn't asked: what is found here may run nowhere,
//! so it must refuse no program. [`each_converted`] asks it, for what costs more than a look.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::dispatch::{instantiate, Rounds, Target};
use crate::generated::demand::depth;
use crate::glue_reach::{members_by_name, Reach};
use crate::hir::{DefId, TyId, TyKind};
use crate::inst_sites::Uses;
use crate::types::contents;

/// How many class types are looked at, and how many methods one may be away from those the program
/// names itself: a method may make an ever larger one of its class (`next(): any { return new
/// Cell<T[]>(…); }`), and each may be one to generate code for.
const MAX_TYPES: usize = 20_000;
const MAX_STEPS: u32 = 4;

/// How deeply a type a function has from its callees may nest the function's type parameters, and how
/// many types a function has: one may call itself at an ever larger type argument (behind a test that
/// it is a primitive, where that is no error).
const MAX_DEPTH: u32 = 8;
const MAX_HELD: usize = 256;

/// The class types a program makes of concrete arguments, whose methods lead to what a check carries.
pub(crate) struct NamedCalls {
    methods: Reach,
    leads: FxHashSet<DefId>,
    /// Those each unit names in terms of its type parameters ([`carry`]).
    named: FxHashMap<DefId, Vec<TyId>>,
    types: Types,
}

impl NamedCalls {
    /// Those of `uses` (with the types they mention), where the units `needing` need something
    /// themselves; `None` where no method could run by name.
    pub(crate) fn of(
        cx: &mut Ctx,
        uses: &[(DefId, Uses)],
        needing: FxHashSet<DefId>,
    ) -> Option<NamedCalls> {
        if needing.is_empty() || !members_by_name(cx) {
            return None;
        }
        let mut methods = Reach::default();
        let leads = leading(cx, uses, needing, &mut methods);
        let mut types = Types::default();
        let named = carry(cx, uses, &leads, &mut types);
        (!types.found.is_empty()).then_some(NamedCalls {
            methods,
            leads,
            named,
            types,
        })
    }

    /// Calls `f` with each method and its class's type arguments, once.
    pub(crate) fn each(mut self, cx: &mut Ctx, mut f: impl FnMut(&mut Ctx, DefId, &[TyId])) {
        let mut seen: FxHashSet<Target> = FxHashSet::default();
        let mut next = 0;
        while let Some(&(t, steps)) = self.types.found.get(next).filter(|_| next < MAX_TYPES) {
            velt_common::give_up::point();
            next += 1;
            let TyKind::Adt(d, args) = cx.ty.kind(t).clone() else {
                continue;
            };
            for (m, args) in self.methods.every(cx, d, &args) {
                if !self.leads.contains(&m) || !seen.insert((m, args.clone())) {
                    continue;
                }
                let further = self.named.get(&m).filter(|_| steps < MAX_STEPS);
                for &t in further.into_iter().flatten() {
                    if let Some(t) = instantiate(cx, t, &args) {
                        self.types.add(cx, t, steps + 1, &self.leads);
                    }
                }
                f(cx, m, &args);
            }
        }
    }
}

/// The units and generic classes that lead to one of `needing`: a unit that instantiates or makes
/// one that does, or names such a class; a class one of whose methods does.
fn leading(
    cx: &mut Ctx,
    uses: &[(DefId, Uses)],
    needing: FxHashSet<DefId>,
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
    let mut out = needing;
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
            if !cx.ty.mentions_param(t) {
                types.add(cx, t, 0, leads);
                continue;
            }
            if n >= written && depth(cx, t, &mut depths) > MAX_DEPTH {
                continue;
            }
            let own = named.entry(*f).or_default();
            if own.len() < MAX_HELD && !own.contains(&t) {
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

/// The class types without type parameters, each once, with how many methods away it was found.
#[derive(Default)]
struct Types {
    found: Vec<(TyId, u32)>,
    /// The types looked at.
    walked: FxHashSet<TyId>,
}

impl Types {
    /// Adds the classes of `leads` that `t` names.
    fn add(&mut self, cx: &Ctx, t: TyId, steps: u32, leads: &FxHashSet<DefId>) {
        let found = &mut self.found;
        each_class(cx, t, &mut self.walked, &mut |t, d| {
            found.extend(leads.contains(&d).then_some((t, steps)))
        });
    }
}

/// Calls `f` once with each method, and its class's type arguments, of the values the program makes
/// dynamic ones: those its own code converts, what they hold, and what such a method gives back, as a
/// call by name does. A conversion in a generic function is of what its callers give.
pub(crate) fn each_converted(
    cx: &mut Ctx,
    uses: &[(DefId, Uses)],
    mut f: impl FnMut(&mut Ctx, DefId, &[TyId]),
) {
    if !members_by_name(cx) {
        return;
    }
    let mut found: Vec<(TyId, u32)> = vec![];
    let mut known: FxHashSet<TyId> = FxHashSet::default();
    let converted = converted(cx, uses, &mut |t| {
        if known.insert(t) {
            found.push((t, 0));
        }
    });
    let mut reach = Reach::default();
    let mut seen: FxHashSet<Target> = FxHashSet::default();
    let mut next = 0;
    while let Some(&(t, steps)) = found.get(next).filter(|_| next < MAX_TYPES) {
        velt_common::give_up::point();
        next += 1;
        for (m, args) in reach.dynamic(cx, t).methods {
            if !seen.insert((m, args.clone())) {
                continue;
            }
            f(cx, m, &args);
            if steps == MAX_STEPS {
                continue;
            }
            let ret = cx.try_fn(m).map(|f| f.ret);
            let made = converted.get(&m).into_iter().flatten().copied();
            for t in ret.into_iter().chain(made) {
                let Some(t) = instantiate(cx, t, &args) else {
                    continue;
                };
                if !cx.ty.mentions_param(t) && known.insert(t) {
                    found.push((t, steps + 1));
                }
            }
        }
    }
}

/// The types of the values each unit of the program's own code makes dynamic ones, in terms of its type
/// parameters, with those of what it calls. Calls `concrete` with those without one.
fn converted(
    cx: &mut Ctx,
    uses: &[(DefId, Uses)],
    concrete: &mut impl FnMut(TyId),
) -> FxHashMap<DefId, Vec<TyId>> {
    let of_std = |cx: &Ctx, d: DefId| match cx.try_fn(d) {
        Some(f) => cx.scopes[f.module].is_std,
        None => cx.declared_in_std(d),
    };
    let units: Vec<&(DefId, Uses)> = (uses.iter()).filter(|(f, _)| !of_std(cx, *f)).collect();
    let reads = (units.iter().enumerate()).flat_map(|(i, (_, u))| u.reads().map(move |d| (i, d)));
    let mut rounds = Rounds::new(units.len(), reads);
    let mut out: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    let mut depths: FxHashMap<TyId, u32> = FxHashMap::default();
    while let Some(i) = rounds.pop() {
        velt_common::give_up::point();
        let (f, u) = units[i];
        let mut found: Vec<TyId> = u.converts.iter().map(|(from, ..)| *from).collect();
        let written = found.len();
        for ((d, args, _), _) in u.calls() {
            for &t in out.get(d).into_iter().flatten() {
                found.push(cx.subst(t, args));
            }
        }
        for c in &u.closures {
            found.extend(out.get(c).into_iter().flatten().copied());
        }
        for (m, args, _) in &u.dyn_calls {
            for &t in out.get(m).into_iter().flatten() {
                found.extend(instantiate(cx, t, args));
            }
        }
        let mut grew = false;
        for (n, t) in found.into_iter().enumerate() {
            if !cx.ty.mentions_param(t) {
                concrete(t);
                continue;
            }
            if n >= written && depth(cx, t, &mut depths) > MAX_DEPTH {
                continue;
            }
            let own = out.entry(*f).or_default();
            if own.len() < MAX_HELD && !own.contains(&t) {
                own.push(t);
                grew = true;
            }
        }
        if grew {
            rounds.changed(*f);
        }
    }
    out
}
