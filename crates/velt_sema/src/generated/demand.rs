//! The concrete instances of generated functions a program reaches: a call `f<T>` of a generated
//! function inside generic code makes the enclosing function need `f<T>` (in terms of its own
//! type parameters); each call of that function substitutes its type arguments, until they are
//! concrete. Closures pass their needs to the enclosing function, and methods dispatched
//! dynamically to every function that mentions their class type ([`crate::dispatch`]), as
//! `crate::json` carries the JSON requirement.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::dispatch::{instantiate, Dispatch, Rounds};
use crate::hir::{DefId, TyId, TyKind};
use crate::types::children;

#[path = "demand_kept.rs"]
pub(crate) mod kept_calls;

/// How deeply what a function needs may nest its type parameters, and how deep the fields of a
/// type without one are followed before [`grows`] asks whether they end. A type may nest deeper
/// than this (#6891).
const MAX_DEPTH: u32 = 32;

/// A concrete instance of a generated function, with the span of the first call reaching it.
pub(crate) type Instance = (DefId, Vec<TyId>, Span);

/// What the demand computations of one check walked: the definitions' uses and the generic
/// interface methods' type arguments. A checked body does not change, so a later computation
/// (after generated code is added, `super::phase`) walks only the definitions made since.
///
/// The uses are walked without the types bodies mention as long as no method that a dynamic
/// call may run (a vtable entry, an interface implementation's or default method) needs
/// instances: those types only say which methods a body may dispatch to (`Dispatch`), and the
/// calls of a method that needs none add nothing. When one does, everything is walked again
/// with them.
#[derive(Clone, Default)]
pub(crate) struct Walked {
    full: bool,
    upto: usize,
    uses: Vec<(DefId, crate::inst_sites::Uses)>,
    margs: Vec<(String, Vec<TyId>)>,
    /// The last result, and how many definitions there were then: the same while there are.
    found: Option<(usize, Vec<Instance>)>,
    /// Every call that reaches each instance, in the order found (the first is the
    /// instance's own): an error a generator reports at the call is reported at each.
    pub sites: FxHashMap<(DefId, Vec<TyId>), Vec<Span>>,
    /// The calls [`may_reach`] recorded, of the definitions below [`Calls::upto`].
    calls: Calls,
    /// The definitions below `upto` that had no code yet when they were walked: std's functions
    /// are checked once something calls them, which may be generated code.
    without_code: Vec<DefId>,
    /// In a check by units, std's definitions collected so far: the walk of std's code the
    /// program has (`lazy_std::walks`) grows as generated code is added, below `upto`.
    std_collected: FxHashSet<DefId>,
}

/// A call: the caller, the callee and the range of its type arguments ([`Calls`]).
type Called = (u32, DefId, std::ops::Range<usize>);

/// Every call and function value of the checked code ([`may_reach`]): caller (a function or a
/// module constant), callee and the range of its type arguments in `targs`, recorded once per
/// body; and the callees of the calls in fields' defaults, listed again each time.
#[derive(Clone, Default)]
struct Calls {
    /// Per definition, whether its body (a function's, a module constant's initializer) is
    /// recorded: one checked on demand after an earlier computation is recorded when it is
    /// checked (a checked body does not change).
    done: Vec<bool>,
    calls: Vec<Called>,
    targs: Vec<TyId>,
    fields: Vec<DefId>,
    /// In a check by units, the functions of std that only code the program doesn't reach calls,
    /// and that lead to a generated one ([`record_unreached`]).
    unreached: FxHashSet<DefId>,
}

/// Every concrete instance of a generated function the checked program reaches, in the order
/// they were found.
pub(crate) fn compute(cx: &mut Ctx) -> Vec<Instance> {
    let mut walked = std::mem::take(&mut cx.gen.binding.walked);
    let found = match &walked.found {
        Some((n, found)) if *n == cx.defs.len() => found.clone(),
        _ => {
            let mut found = compute_with(cx, &mut walked);
            // A type with an error in it (an unknown name, a bad type argument) is reported
            // where it is written: no generator is asked about it, which would report it again
            // as a value it cannot handle (`_`).
            let mut clean = FxHashSet::default();
            found.retain(|(_, targs, _)| !reaches_error(cx, targs, &mut clean));
            let mut plain = FxHashSet::default();
            found.retain(|(d, targs, _)| {
                !super::plain_data::does_without(cx, *d, targs, &mut plain)
            });
            walked.found = Some((cx.defs.len(), found.clone()));
            found
        }
    };
    cx.gen.binding.walked = walked;
    found
}

/// Does no concrete code reach a generated function ([`may_reach`])? Told without the instances
/// themselves; what is recorded for the answer is there for [`compute`].
pub(crate) fn none(cx: &mut Ctx) -> bool {
    let mut walked = std::mem::take(&mut cx.gen.binding.walked);
    let none = match &walked.found {
        Some((n, found)) if *n == cx.defs.len() => found.is_empty(),
        _ if !walked.uses.is_empty() => false,
        _ => {
            crate::body::lazy_std::prepare_walk(cx);
            let generated = generated_fns(cx);
            generated.is_empty()
                || matches!(may_reach(cx, &generated, &mut walked.calls), Reach::None)
        }
    };
    cx.gen.binding.walked = walked;
    none
}

/// The generated functions of the program: in a check by units all of std's, as code the program
/// doesn't reach may lead to one ([`record_unreached`]).
fn generated_fns(cx: &Ctx) -> FxHashSet<DefId> {
    let of_std = match cx.units_stage == crate::units::Stage::App {
        true => &cx.unit_sums.generated_fns[..],
        false => &[],
    };
    (cx.generated_fns()).chain(of_std.iter().copied()).collect()
}

/// Do the types `targs` reach an error type, through their parts or the fields of the object
/// types among them? `clean`: types known to reach none (from earlier calls), grown by this one.
fn reaches_error(cx: &mut Ctx, targs: &[TyId], clean: &mut FxHashSet<TyId>) -> bool {
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut stack: Vec<TyId> = targs.to_vec();
    while let Some(t) = stack.pop() {
        if clean.contains(&t) || !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t).clone();
        if matches!(kind, TyKind::Error) {
            return true;
        }
        if let TyKind::Adt(d, args) = &kind {
            // Its fields never end: the program is refused for it (`crate::expansive_types`).
            if cx.cut_growing(*d, args) {
                continue;
            }
            let fields: Vec<TyId> = (cx.adt(*d).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| f.ty))
                .collect();
            for f in fields {
                stack.push(cx.subst(f, args));
            }
        }
        stack.extend(children(&kind));
    }
    clean.extend(seen);
    false
}

fn compute_with(cx: &mut Ctx, walked: &mut Walked) -> Vec<Instance> {
    // In a check by units, of std's code the program has (`lazy_std::walks`).
    crate::body::lazy_std::prepare_walk(cx);
    let generated = crate::timings::pass("demand::generated", || generated_fns(cx));
    if generated.is_empty() {
        return vec![];
    }
    if walked.uses.is_empty() {
        let reach = crate::timings::pass("demand::may_reach", || {
            may_reach(cx, &generated, &mut walked.calls)
        });
        match reach {
            Reach::None => return vec![],
            Reach::Units(units) => {
                // Only these units can add to the result: walked alone, and in full by a later
                // computation (nothing is kept for it to start from).
                let uses = crate::timings::pass("demand::collect", || {
                    crate::inst_sites::collect_units(cx, &units)
                });
                let mut sites = FxHashMap::default();
                let (found, method_needs) = crate::timings::pass("demand::propagate", || {
                    propagate(cx, &uses, &[], &generated, &mut sites)
                });
                if !method_needs {
                    walked.sites = sites;
                    return found;
                }
                // More code only adds needs: everything is walked with its types at once.
                walked.full = true;
            }
            Reach::All => {}
            Reach::Methods => walked.full = true,
        }
    }
    loop {
        let from = walked.upto;
        walked.upto = cx.defs.len();
        let full = walked.full;
        if full {
            crate::body::lazy_std::prepare_walk(cx);
            let had: Vec<DefId> = (from as u32..cx.defs.len() as u32)
                .map(DefId)
                .filter(|&d| crate::body::lazy_std::walks(cx, d))
                .collect();
            note_method_args(cx, walked, &had);
        }
        let mut new = crate::timings::pass("demand::collect", || {
            crate::inst_sites::collect_from(cx, false, from, full)
        });
        crate::check_work::add_demand_bodies(new.len());
        collect_checked_since(cx, walked, (from, full), &mut new);
        collect_std_reached(cx, walked, full, &mut new);
        let mut dispatch = Dispatch::default();
        for (_, u) in &mut new {
            for (t, span) in &u.types {
                for (m, args) in dispatch.targets(cx, *t) {
                    u.dyn_calls.push((m, args, *span));
                }
            }
        }
        walked.uses.extend(new);
        let mut sites = FxHashMap::default();
        let (found, method_needs) = crate::timings::pass("demand::propagate", || {
            propagate(cx, &walked.uses, &walked.margs, &generated, &mut sites)
        });
        walked.sites = sites;
        if full || !method_needs {
            return found;
        }
        // The calls stay: they tell which of std's code only a package's unreached code calls.
        *walked = Walked {
            full: true,
            calls: std::mem::take(&mut walked.calls),
            ..Walked::default()
        };
    }
}

/// Does definition `d` have the code the walks read: a function's body, a constant's initializer?
fn has_code(cx: &Ctx, d: DefId) -> bool {
    match &cx.info[d.0 as usize] {
        crate::defs::DefInfo::Global(g) => g.init.is_some(),
        _ => cx.defs.get(d.0 as usize).is_some_and(|x| x.is_some()),
    }
}

/// Add to `new` the units of the code made since the last collection for definitions that are older
/// than `from`, where it starts, and note those that have none yet.
fn collect_checked_since(
    cx: &mut Ctx,
    walked: &mut Walked,
    (from, types): (usize, bool),
    new: &mut Vec<(DefId, crate::inst_sites::Uses)>,
) {
    let (made, mut without): (Vec<DefId>, Vec<DefId>) = std::mem::take(&mut walked.without_code)
        .into_iter()
        .partition(|&d| has_code(cx, d));
    // A finished unit's definitions have theirs, and reading one decodes it.
    let own = from.max(cx.unit_base as usize) as u32..cx.defs.len() as u32;
    without.extend(own.map(DefId).filter(|&d| !has_code(cx, d)));
    walked.without_code = without;
    if made.is_empty() {
        return;
    }
    let units: FxHashSet<DefId> = made.iter().copied().collect();
    new.extend(crate::inst_sites::collect_of(cx, types, &units));
    crate::check_work::add_demand_bodies(made.len());
    if types {
        note_method_args(cx, walked, &made);
    }
}

/// In the app's stage of a check by units, add to `new` the units of std's code the program has
/// now that no collection had yet: a std function generated code calls is reached once that code
/// is added, though its definition is older than the collection's start (lazy std would load it
/// then, as a new definition).
fn collect_std_reached(
    cx: &mut Ctx,
    walked: &mut Walked,
    types: bool,
    new: &mut Vec<(DefId, crate::inst_sites::Uses)>,
) {
    if cx.units_stage != crate::units::Stage::App {
        return;
    }
    let base = cx.unit_base;
    (walked.std_collected).extend(new.iter().map(|(d, _)| *d).filter(|d| d.0 < base));
    let extra: FxHashSet<DefId> = (crate::body::lazy_std::units_live_set(cx).into_iter())
        .chain(walked.calls.unreached.iter().copied())
        .filter(|d| d.0 < base && !walked.std_collected.contains(d))
        .collect();
    if extra.is_empty() {
        return;
    }
    new.extend(crate::inst_sites::collect_of(cx, types, &extra));
    crate::check_work::add_demand_bodies(extra.len());
    if types {
        let mut extra: Vec<DefId> = extra.iter().copied().collect();
        extra.sort_unstable();
        note_method_args(cx, walked, &extra);
    }
    walked.std_collected.extend(extra);
}

/// What [`may_reach`] found: the units of code ([`crate::inst_sites::Uses`]) the demand has to
/// walk.
enum Reach {
    /// None: no concrete code reaches a generated function.
    None,
    /// These function bodies and module constants' initializers: every other unit neither
    /// names a generated function nor calls one of these.
    Units(FxHashSet<DefId>),
    /// All of them.
    All,
    /// All of them with the types they mention: a method a dynamic call may run leads to one.
    Methods,
}

/// Which code may reach a concrete instance of one of the `generated` functions, in one pass
/// over the bodies, module constants and field defaults that records their calls.
///
/// The functions leading to an instance are those naming a generated function at type
/// arguments that mention their type parameters, and, until none is added, the callers of
/// those, with the type parameters (by index) the instances depend on. A call of one at type
/// arguments without the caller's type parameters at those indices reaches a concrete
/// instance, as does a concrete call of a generated function: the units the demand walks are
/// those functions and the callers with such calls (none when nothing concrete calls them, as
/// in a program whose only such code is `Map`'s generic comparisons). Everything is walked when
/// one of the functions runs other than by a call (a method a dynamic call may run, a closure,
/// a constructor) or a field's default calls one. Like [`propagate`], which the units then go
/// through, it leaves guards out (they only leave instances out).
fn may_reach(cx: &mut Ctx, generated: &FxHashSet<DefId>, recorded: &mut Calls) -> Reach {
    use crate::defs::DefInfo;
    use crate::types::collect_params;
    record_calls(cx, generated, recorded);
    let Calls {
        calls,
        targs,
        fields,
        ..
    } = &*recorded;
    // A field's default runs wherever its class is constructed: not followed.
    if fields.iter().any(|d| generated.contains(d)) {
        return Reach::All;
    }
    let constant = |c: u32| matches!(cx.info[c as usize], DefInfo::Global(_));
    // The functions leading to an instance, with the type parameters it depends on.
    let mut leads: FxHashMap<DefId, Vec<u32>> = FxHashMap::default();
    // The units with a concrete call of a generated function or of one of `leads`.
    let mut concrete: FxHashSet<DefId> = FxHashSet::default();
    for (caller, callee, range) in calls {
        if !generated.contains(callee) {
            continue;
        }
        let mut params = vec![];
        for t in &targs[range.clone()] {
            collect_params(&cx.ty, *t, &mut params);
        }
        if params.is_empty() || constant(*caller) {
            concrete.insert(DefId(*caller));
        } else {
            add_params(leads.entry(DefId(*caller)).or_default(), &params);
        }
    }
    let mut grew = !leads.is_empty();
    while grew {
        grew = false;
        for (caller, callee, range) in calls {
            let Some(needed) = leads.get(callee).cloned() else {
                continue;
            };
            let args = &targs[range.clone()];
            let mut params = vec![];
            let mut reaches = constant(*caller);
            for i in needed {
                // Past the arguments, the parameter stays one (as `Types::subst` leaves it).
                let Some(t) = args.get(i as usize) else {
                    add_params(&mut params, &[i]);
                    continue;
                };
                let mut mentioned = vec![];
                collect_params(&cx.ty, *t, &mut mentioned);
                reaches |= mentioned.is_empty();
                add_params(&mut params, &mentioned);
            }
            // Both can hold: `f<T>` calling `g<T, Rows>` (an instance of each kind of need of
            // `g`'s) is a unit with a concrete call and leads to an instance through its own
            // callers, at `T`.
            if reaches {
                concrete.insert(DefId(*caller));
            }
            if !params.is_empty() {
                let own = leads.entry(DefId(*caller)).or_default();
                grew |= add_params(own, &params);
            }
        }
    }
    if fields.iter().any(|d| leads.contains_key(d)) {
        return Reach::All;
    }
    let mut targets: Option<FxHashSet<DefId>> = None;
    let mut elsewhere = false;
    for d in leads.keys() {
        use crate::defs::FnKind;
        match cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(f)) => match f.kind {
                FnKind::Free | FnKind::Static | FnKind::Extern => {}
                FnKind::Method => {
                    if (targets.get_or_insert_with(|| dispatch_targets(cx))).contains(d) {
                        return Reach::Methods;
                    }
                }
                FnKind::IfaceDefault => return Reach::Methods,
                FnKind::Ctor | FnKind::Closure => elsewhere = true,
            },
            _ => elsewhere = true,
        }
    }
    if elsewhere {
        return Reach::All;
    }
    if concrete.is_empty() {
        return Reach::None;
    }
    concrete.extend(leads.into_keys());
    Reach::Units(concrete)
}

/// Record the calls of the bodies checked since the last time (each body once), and list the
/// callees of the fields' defaults again. Of std's unit in a check by units, the calls it keeps
/// ([`kept_calls`]).
fn record_calls(cx: &mut Ctx, generated: &FxHashSet<DefId>, recorded: &mut Calls) {
    let Calls {
        done,
        calls,
        targs,
        fields,
        unreached,
    } = recorded;
    done.resize(cx.info.len().max(cx.defs.len()), false);
    fields.clear();
    let mut look = |caller: DefId, callee: DefId, args: &[TyId]| {
        calls.push((caller.0, callee, targs.len()..targs.len() + args.len()));
        targs.extend_from_slice(args);
    };
    // In a check by units, std's code the program has (`lazy_std::walks`): the rest is never
    // called, as std lazy std doesn't load. Asked before a definition is read (reading one of a
    // unit's decodes it); one left out is looked at once a later walk has it.
    crate::body::lazy_std::prepare_walk(cx);
    let cx = &*cx;
    let kept = kept_calls::Kept::of(cx, generated);
    // The callees of the program's fields' defaults come after those of std's.
    let mut own_fields = None;
    for (i, done) in done.iter_mut().enumerate().take(cx.info.len()) {
        let d = DefId(i as u32);
        if !crate::body::lazy_std::walks(cx, d) {
            continue;
        }
        if d.0 >= cx.unit_base {
            own_fields.get_or_insert(fields.len());
        }
        match kept.field_calls(cx, d) {
            Some(callees) => fields.extend(callees.iter().map(|(_, callee)| *callee)),
            None => kept_calls::field_calls_in(cx, d, &mut |callee| fields.push(callee)),
        }
        if *done {
            continue;
        }
        *done = match kept.calls(cx, d) {
            Some(calls) => {
                calls
                    .iter()
                    .for_each(|(d, callee, args)| look(*d, *callee, args));
                true
            }
            None => kept_calls::calls_in(cx, d, &mut |callee, args| look(d, callee, args)),
        };
    }
    let own_fields = &fields[own_fields.unwrap_or(fields.len())..];
    record_unreached(cx, &kept, own_fields, (calls, targs), unreached);
}

/// In the app's stage of a check by units: record the calls of std's functions that lead to a
/// generated one where only code calls them that the program doesn't reach: a dependency package's,
/// or the default of a field (`own_fields`: their callees) of a class nothing makes. Such code is
/// checked whole (`lazy_std`'s live set leaves it out, and with it what of std it alone calls), and
/// a whole-program check has std's bodies it calls: what a generator refuses for a type there
/// (`JSON.parse<{ a: number | undefined }>`) is an error of the program.
fn record_unreached(
    cx: &Ctx,
    kept: &kept_calls::Kept,
    own_fields: &[DefId],
    (calls, targs): (&mut Vec<Called>, &mut Vec<TyId>),
    unreached: &mut FxHashSet<DefId>,
) {
    if cx.units_stage != crate::units::Stage::App {
        return;
    }
    let mut work: Vec<DefId> = (calls.iter())
        .filter(|(caller, ..)| *caller >= cx.unit_base)
        .map(|(_, callee, _)| *callee)
        .chain(own_fields.iter().copied())
        .collect();
    while let Some(d) = work.pop() {
        if unreached.contains(&d) || crate::body::lazy_std::walks(cx, d) {
            continue;
        }
        let Some(of_d) = kept.calls(cx, d).filter(|c| !c.is_empty()) else {
            continue;
        };
        unreached.insert(d);
        for (caller, callee, args) in of_d {
            calls.push((caller.0, *callee, targs.len()..targs.len() + args.len()));
            targs.extend_from_slice(args);
            work.push(*callee);
        }
    }
}

/// Add `params` to `to` (a set as a list); whether any was new.
fn add_params(to: &mut Vec<u32>, params: &[u32]) -> bool {
    let n = to.len();
    for p in params {
        if !to.contains(p) {
            to.push(*p);
        }
    }
    to.len() > n
}

/// The concrete instances `uses` reach, and whether a method needs instances.
fn propagate(
    cx: &mut Ctx,
    uses: &[(DefId, crate::inst_sites::Uses)],
    margs: &[(String, Vec<TyId>)],
    generated: &FxHashSet<DefId>,
    sites: &mut FxHashMap<(DefId, Vec<TyId>), Vec<Span>>,
) -> (Vec<Instance>, bool) {
    let reads = uses
        .iter()
        .enumerate()
        .flat_map(|(i, (_, u))| u.reads().map(move |d| (i, d)));
    let mut rounds = Rounds::new(uses.len(), reads);
    // Each need carries guard bits (`inst_sites::carry_guard`): a call inside a primitive guard
    // of a type parameter is not instantiated where that parameter is an object, so generic
    // recursion that grows its type argument there stops (#1251), as the JSON check does.
    let mut needs: FxHashMap<DefId, Vec<(DefId, Vec<TyId>, u64)>> = FxHashMap::default();
    let mut found: Vec<Instance> = vec![];
    let mut seen: FxHashSet<(DefId, Vec<TyId>)> = FxHashSet::default();
    let mut depths: FxHashMap<TyId, u32> = FxHashMap::default();
    let mut finite: FxHashSet<TyId> = FxHashSet::default();
    while let Some(i) = rounds.pop() {
        let (f, u) = &uses[i];
        let mut reqs: Vec<(DefId, Vec<TyId>, Span, u64)> = vec![];
        for (k, (d, targs, span)) in u.calls.iter().enumerate() {
            let site = u.guards.get(k).copied().unwrap_or(0);
            if generated.contains(d) {
                reqs.push((*d, targs.clone(), *span, site));
            }
            for (g, gt, need) in needs.get(d).into_iter().flatten() {
                let Some(bits) = crate::inst_sites::carry_guard(cx, *need, targs, site) else {
                    continue;
                };
                let gt = gt.iter().map(|t| cx.subst(*t, targs)).collect();
                reqs.push((*g, gt, *span, bits));
            }
        }
        for c in &u.closures {
            for (g, gt, need) in needs.get(c).into_iter().flatten() {
                reqs.push((*g, gt.clone(), cx.def_spans[c.0 as usize], *need));
            }
        }
        for (m, args, span) in &u.dyn_calls {
            // A generic method called through an interface: at every method type argument
            // list such calls give (lowering builds one table entry per instantiation).
            // The method's generics list its owner's first.
            let own = cx
                .fn_info(*m)
                .generics
                .names
                .len()
                .saturating_sub(args.len());
            let lists: Vec<Vec<TyId>> = match own {
                0 => vec![args.clone()],
                n => {
                    let full = cx.fn_info(*m).name.clone();
                    let name = full.rsplit(['.', ':']).next().unwrap_or(&full).to_string();
                    (margs.iter())
                        .filter(|(k, a)| *k == name && a.len() == n)
                        .map(|(_, a)| [args.clone(), a.clone()].concat())
                        .collect()
                }
            };
            for (g, gt, need) in needs.get(m).into_iter().flatten() {
                for args in &lists {
                    let Some(bits) = crate::inst_sites::carry_guard(cx, *need, args, 0) else {
                        continue;
                    };
                    let gt: Option<Vec<TyId>> =
                        gt.iter().map(|t| instantiate(cx, *t, args)).collect();
                    if let Some(gt) = gt {
                        reqs.push((*g, gt, *span, bits));
                    }
                }
            }
        }
        let mut grew = false;
        for (g, gt, span, bits) in reqs {
            // Growing generic recursion (`f<T[]>` in `f<T>`) has endless instances, which
            // `instantiation_cycles` reports after this ran (`super::phase`): carried no deeper.
            // So has a type whose fields never end, which `expansive_types` reports.
            if gt.iter().any(|t| grows(cx, *t, &mut depths, &mut finite)) {
                continue;
            }
            if gt.iter().any(|t| cx.ty.mentions_param(*t)) {
                let n = needs.entry(*f).or_default();
                if !n.iter().any(|(d, a, b)| *d == g && *a == gt && *b == bits) {
                    n.push((g, gt, bits));
                    grew = true;
                }
            } else {
                let at = sites.entry((g, gt.clone())).or_default();
                if !at.contains(&span) {
                    at.push(span);
                }
                if seen.insert((g, gt.clone())) {
                    found.push((g, gt, span));
                }
            }
        }
        if grew {
            rounds.changed(*f);
        }
    }
    // Only a method some class's vtable or some interface implementation holds is dispatched
    // to, or an interface's default one (a need may also be a class's, from a field
    // initializer, or a method only ever called directly, as `expect(x).toEqual` and `Map`'s
    // comparison are): only then can the types bodies mention add instances.
    let method_needs = {
        use crate::defs::{DefInfo, FnKind};
        let mut targets: Option<FxHashSet<DefId>> = None;
        (needs.keys()).any(|d| match cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(f)) if f.kind == FnKind::IfaceDefault => true,
            Some(DefInfo::Fn(f)) if f.kind == FnKind::Method => targets
                .get_or_insert_with(|| dispatch_targets(cx))
                .contains(d),
            _ => false,
        })
    };
    (found, method_needs)
}

/// Every method a dynamic call may run: the vtable entries of the classes and the methods of
/// the interface implementations (what `Dispatch::targets` draws from).
fn dispatch_targets(cx: &Ctx) -> FxHashSet<DefId> {
    let mut out: FxHashSet<DefId> = FxHashSet::default();
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        if let Some(v) = cx.vtable_of(DefId(i as u32)) {
            out.extend(v.iter().copied());
        }
    }
    for imp in cx.impls.iter().filter(|i| cx.has_impl(i)) {
        out.extend(imp.methods.iter().copied());
    }
    out
}

/// Adds [`dyn_method_args`] of the bodies of `of` to those known.
fn note_method_args(cx: &mut Ctx, walked: &mut Walked, of: &[DefId]) {
    for m in dyn_method_args(cx, of) {
        if !walked.margs.contains(&m) {
            walked.margs.push(m);
        }
    }
}

/// The concrete type arguments of the generic interface methods the program calls through an
/// interface value or a bounded type parameter (`Callee::Dyn`, `Callee::ParamMethod`), by the
/// method's name, in the bodies of `of`: by units those of std's code that the program has alone,
/// as reading one of a unit's decodes it.
fn dyn_method_args(cx: &mut Ctx, of: &[DefId]) -> Vec<(String, Vec<TyId>)> {
    let mut calls: Vec<(DefId, u32, Vec<TyId>)> = vec![];
    // Read in place (a finished unit's, in a check by units, is never written).
    let tys = &cx.ty;
    crate::check_work::add_demand_bodies(of.len());
    for d in of {
        let Some(crate::hir::Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        crate::visit_ref::exprs(&f.body.block, &mut |e: &crate::hir::Expr| {
            let crate::hir::ExprKind::Call { callee, args } = &e.kind else {
                return;
            };
            match callee {
                crate::hir::Callee::Dyn {
                    slot,
                    method_type_args,
                } if !method_type_args.is_empty() => {
                    if let Some(TyKind::Dyn(iface, _)) =
                        args.first().map(|a| tys.kind(a.ty).clone())
                    {
                        calls.push((iface, *slot, method_type_args.clone()));
                    }
                }
                crate::hir::Callee::ParamMethod {
                    iface,
                    slot,
                    method_type_args,
                    ..
                } if !method_type_args.is_empty() => {
                    calls.push((*iface, *slot, method_type_args.clone()));
                }
                _ => {}
            }
        });
    }
    let mut out: Vec<(String, Vec<TyId>)> = vec![];
    for (iface, slot, targs) in calls {
        if targs.iter().any(|t| cx.ty.mentions_param(*t)) {
            continue;
        }
        let Some(name) = cx
            .iface(iface)
            .and_then(|i| i.methods.get(slot as usize))
            .map(|m| m.name.clone())
        else {
            continue;
        };
        if !out.iter().any(|(n, a)| *n == name && *a == targs) {
            out.push((name, targs));
        }
    }
    out
}

/// Would the instances at `t` have no end: a type that nests a type parameter deeper and deeper,
/// or one that reaches a type whose fields never end (`crate::expansive_types`)? `depths` and
/// `finite` (types whose fields end) hold what is known.
fn grows(
    cx: &mut Ctx,
    t: TyId,
    depths: &mut FxHashMap<TyId, u32>,
    finite: &mut FxHashSet<TyId>,
) -> bool {
    if cx.ty.mentions_param(t) {
        return depth(cx, t, depths) > MAX_DEPTH;
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut level = vec![t];
    let (mut deep, mut many) = (0, 1024);
    while !level.is_empty() {
        let mut next = vec![];
        for t in std::mem::take(&mut level) {
            if finite.contains(&t) || !seen.insert(t) {
                continue;
            }
            next.extend(parts(cx, t));
            // Fields that branch are many before they are deep.
            if seen.len() == many {
                many *= 2;
                if reaches_expansive(cx, &seen) {
                    return true;
                }
            }
        }
        deep += 1;
        if deep % MAX_DEPTH == 0 && reaches_expansive(cx, &seen) {
            return true;
        }
        level = next;
    }
    finite.extend(seen);
    false
}

/// Is one of `types` an instance of a type whose fields never end?
fn reaches_expansive(cx: &Ctx, types: &FxHashSet<TyId>) -> bool {
    let mut defs: FxHashSet<DefId> = FxHashSet::default();
    for t in types {
        if let TyKind::Adt(d, args) = cx.ty.kind(*t) {
            if !args.is_empty() {
                defs.insert(*d);
            }
        }
    }
    (defs.iter()).any(|d| crate::expansive_types::is_expansive(cx, *d))
}

/// The types `t` is made of, with an object type's fields.
fn parts(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let mut out = children(cx.ty.kind(t));
    if let TyKind::Adt(o, args) = cx.ty.kind(t).clone() {
        if cx.is_object_type(t) {
            let fields: Vec<TyId> = (cx.adt(o).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| f.ty))
                .collect();
            out.extend(fields.into_iter().map(|f| match args.is_empty() {
                true => f,
                false => cx.subst(f, &args),
            }));
        }
    }
    out
}

/// How deeply `t` nests a type parameter (at most [`MAX_DEPTH`] + 1; 0 without one), an object
/// type through its fields; a type met again on the way (a recursive type) adds nothing. `memo`
/// holds what is known.
fn depth(cx: &mut Ctx, t: TyId, memo: &mut FxHashMap<TyId, u32>) -> u32 {
    if let Some(&d) = memo.get(&t) {
        return d;
    }
    memo.insert(t, 0);
    let mut most = 0;
    for k in parts(cx, t) {
        if cx.ty.mentions_param(k) {
            most = most.max(depth(cx, k, memo) + 1);
        }
        if most > MAX_DEPTH {
            break;
        }
    }
    memo.insert(t, most);
    most
}
