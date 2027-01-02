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

#[path = "demand_growth.rs"]
mod growth;
pub(crate) use growth::depth;
use growth::{grows, Lineage, Step};
#[path = "demand_kept.rs"]
pub(crate) mod kept_calls;
#[path = "demand_unit.rs"]
pub(crate) mod of_unit;
use of_unit::MethodArgs;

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
/// with them. So when a method does that a dynamic value may run by name (`crate::named_calls`).
#[derive(Clone, Default)]
pub(crate) struct Walked {
    full: bool,
    upto: usize,
    uses: Vec<(DefId, crate::inst_sites::Uses)>,
    margs: Vec<(String, Vec<TyId>)>,
    /// The calls of generic interface methods in generic functions at type arguments that name the
    /// function's: followed to its callers ([`propagate`]), they give more of `margs`.
    open: FxHashMap<DefId, Vec<(String, Vec<TyId>)>>,
    /// What made those of `margs` that `open` gave.
    lineage: Lineage,
    /// The last result, and how many definitions there were then: the same while there are.
    found: Option<(usize, Vec<Instance>)>,
    /// Every call that reaches each instance, in the order found (the first is the
    /// instance's own): an error a generator reports at the call is reported at each.
    pub sites: FxHashMap<(DefId, Vec<TyId>), Vec<Span>>,
    /// The calls [`may_reach`] recorded, of the definitions below [`Calls::upto`].
    calls: Calls,
    /// In a check by units, std's definitions collected so far: the walk of std's code the
    /// program has (`lazy_std::walks`) grows as generated code is added, below `upto`.
    std_collected: FxHashSet<DefId>,
    /// It reads every definition of std's unit ([`compare`]).
    every: bool,
    /// It counts what only code not reached so far calls also where everything is walked ([`of_unit::late`]).
    late: bool,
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
            compare(cx, &found);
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

/// `VELT_UNITS_KEPT_CHECK`: reading every definition the program has of std's unit finds the
/// instances `found`, for which those that add nothing were left out ([`of_unit`]).
fn compare(cx: &mut Ctx, found: &[Instance]) {
    if cx.units_stage != crate::units::Stage::App || !crate::body::lazy_std::kept_check() {
        return;
    }
    let mut walked = Walked {
        every: true,
        ..Walked::default()
    };
    let every = compute_with(cx, &mut walked);
    let set = |of: &[Instance]| -> FxHashSet<(DefId, Vec<TyId>)> {
        of.iter().map(|(d, targs, _)| (*d, targs.clone())).collect()
    };
    let (every, found) = (set(&every), set(found));
    assert!(
        every == found,
        "ICE: std's unit leaves out what adds to the demand: {:?}",
        every.symmetric_difference(&found).collect::<Vec<_>>()
    );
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
                let (found, method_needs, _) = crate::timings::pass("demand::propagate", || {
                    propagate(
                        cx,
                        &uses,
                        (&mut vec![], &mut Lineage::default()),
                        &FxHashMap::default(),
                        &generated,
                        &mut sites,
                    )
                });
                if !method_needs {
                    walked.sites = sites;
                    return found;
                }
            }
            Reach::All => {}
        }
    }
    loop {
        let from = walked.upto;
        walked.upto = cx.defs.len();
        let full = walked.full;
        if full {
            for m in of_unit::method_args(cx, from) {
                if !walked.margs.contains(&m) {
                    walked.margs.push(m);
                }
            }
            for i in from..cx.defs.len() {
                let d = DefId(i as u32);
                let open = of_unit::args_in(cx, d, true);
                if !open.is_empty() {
                    walked.open.insert(d, open);
                }
            }
        }
        let mut new = crate::timings::pass("demand::collect", || {
            of_unit::uses_from(cx, from, full, walked.every)
        });
        collect_std_reached(cx, walked, full, &mut new);
        let mut dispatch = Dispatch::default();
        for (_, u) in &mut new {
            velt_common::give_up::point();
            u.dispatch(cx, &mut dispatch);
        }
        walked.uses.extend(new);
        let mut sites = FxHashMap::default();
        let (mut found, method_needs, needs) = crate::timings::pass("demand::propagate", || {
            let (uses, margs) = (&walked.uses, (&mut walked.margs, &mut walked.lineage));
            propagate(cx, uses, margs, &walked.open, &generated, &mut sites)
        });
        if full {
            add_named(cx, &walked.uses, &needs, &mut found, &mut sites);
        }
        walked.sites = sites;
        if full || !method_needs {
            return found;
        }
        let mut calls = Calls::default();
        if walked.late {
            calls.unreached = std::mem::take(&mut walked.calls.unreached);
        }
        *walked = Walked {
            full: true,
            every: walked.every,
            late: walked.late,
            calls,
            ..Walked::default()
        };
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
    let extra: FxHashSet<DefId> = (crate::body::lazy_std::units_live_set(cx).set().iter())
        .copied()
        .chain(walked.calls.unreached.iter().copied())
        .filter(|d| d.0 < base && !walked.std_collected.contains(d))
        .filter(|d| walked.every || of_unit::adds(cx, *d))
        .collect();
    if extra.is_empty() {
        return;
    }
    new.extend(crate::inst_sites::collect_of(cx, types, &extra));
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
    let elsewhere = leads.keys().any(|d| {
        use crate::defs::FnKind;
        match cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(f)) => match f.kind {
                FnKind::Free | FnKind::Static | FnKind::Extern => false,
                FnKind::Method => {
                    (targets.get_or_insert_with(|| dispatch_targets(cx))).contains(d)
                        || runs_by_name(cx, *d)
                }
                FnKind::Ctor | FnKind::IfaceDefault | FnKind::Closure => true,
            },
            _ => true,
        }
    });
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
    // Those of the defaults of the program's fields.
    let mut own_fields = vec![];
    for (i, done) in done.iter_mut().enumerate().take(cx.info.len()) {
        let d = DefId(i as u32);
        if !crate::body::lazy_std::walks(cx, d) {
            continue;
        }
        let before = fields.len();
        match kept.field_calls(cx, d) {
            Some(callees) => fields.extend(callees.iter().map(|(_, callee)| *callee)),
            None => kept_calls::field_calls_in(cx, d, &mut |callee| fields.push(callee)),
        }
        if checked_whole(cx, d) {
            own_fields.extend_from_slice(&fields[before..]);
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
    record_unreached(cx, &kept, &own_fields, (calls, targs), unreached);
}

/// Is `d` code of the program or of a package, which is checked whether or not it is reached?
fn checked_whole(cx: &Ctx, d: DefId) -> bool {
    d.0 >= cx.unit_base || cx.of_unit_package(d)
}

/// In the app's stage of a check by units: record the calls of std's functions that lead to a
/// generated one where only code calls them that the program doesn't reach: a dependency package's,
/// or the default of a field (`own_fields`: their callees) of a class nothing makes. Such code is
/// checked whole ([`checked_whole`]; `lazy_std`'s live set leaves it out, and with it what of std it
/// alone calls), and a whole-program check has std's bodies it calls: what a generator refuses for a type there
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
        .filter(|(caller, ..)| checked_whole(cx, DefId(*caller)))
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

/// A need found on a visit: of what, at which type arguments, by which call, under which guards, and
/// the list and the step that made it, of a list of type arguments.
type Required = (DefId, Vec<TyId>, Span, u64, Option<(MethodArgs, Step)>);

/// The instances each unit needs in terms of its type parameters, with their guard bits.
type Needs = FxHashMap<DefId, Vec<(DefId, Vec<TyId>, u64)>>;

/// The concrete instances `uses` reach, whether a method needs instances, and what each unit does.
fn propagate(
    cx: &mut Ctx,
    uses: &[(DefId, crate::inst_sites::Uses)],
    (margs, lineage): (&mut Vec<MethodArgs>, &mut Lineage),
    open: &FxHashMap<DefId, Vec<(String, Vec<TyId>)>>,
    generated: &FxHashSet<DefId>,
    sites: &mut FxHashMap<(DefId, Vec<TyId>), Vec<Span>>,
) -> (Vec<Instance>, bool, Needs) {
    let reads = uses
        .iter()
        .enumerate()
        .flat_map(|(i, (_, u))| u.reads().map(move |d| (i, d)));
    let mut rounds = Rounds::new(uses.len(), reads);
    // Each need carries guard bits (`inst_sites::carry_guard`): a call inside a primitive guard
    // of a type parameter is not instantiated where that parameter is an object, so generic
    // recursion that grows its type argument there stops (#1251), as the JSON check does.
    let mut needs = Needs::default();
    let mut found: Vec<Instance> = vec![];
    let mut seen: FxHashSet<(DefId, Vec<TyId>)> = FxHashSet::default();
    let mut depths: FxHashMap<TyId, u32> = FxHashMap::default();
    let mut finite: FxHashSet<TyId> = FxHashSet::default();
    let mut generic_closures = false;
    // A call of a generic method in a generic function (`open`) is a need of the function too: of
    // no definition, but of the number below that stands for the method's name. At concrete types it
    // is one more of `margs`, which every function is asked again for.
    let mut names: Vec<String> = vec![];
    for (k, _) in open.values().flatten() {
        if !names.contains(k) {
            names.push(k.clone());
        }
    }
    let number = |k: &String| {
        let at = names.iter().position(|n| n == k).unwrap_or(0);
        DefId(u32::MAX - at as u32)
    };
    let is_name = |g: DefId| names.get((u32::MAX - g.0) as usize).is_some();
    // The functions that read `margs`.
    let readers: Vec<usize> = (uses.iter().enumerate())
        .filter(|(_, (_, u))| !u.closures.is_empty() || !u.dyn_calls.is_empty())
        .map(|(i, _)| i)
        .collect();
    while let Some(i) = rounds.pop() {
        velt_common::give_up::point();
        let (f, u) = &uses[i];
        // With what made it, of a list (`lineage`).
        let mut reqs: Vec<Required> = vec![];
        for (k, args) in open.get(f).into_iter().flatten() {
            reqs.push((number(k), args.clone(), Span::DUMMY, 0, None));
        }
        for ((d, targs, span), site) in u.calls() {
            if generated.contains(d) {
                reqs.push((*d, targs.clone(), *span, site, None));
            }
            for (g, gt, need) in needs.get(d).into_iter().flatten() {
                let Some(bits) = crate::inst_sites::carry_guard(cx, *need, targs, site) else {
                    continue;
                };
                let gt = gt.iter().map(|t| cx.subst(*t, targs)).collect();
                reqs.push((*g, gt, *span, bits, None));
            }
        }
        for c in &u.closures {
            let Some(of_c) = needs.get(c) else { continue };
            let at = cx.def_spans[c.0 as usize];
            // A generic closure's own type parameters follow the enclosing function's: it runs at
            // those of each call of a generic function value (hir_encodings.md "Generic function
            // values"), whichever value is called.
            let outer = params_around(cx, *f);
            let own = (cx.fn_info(*c).generics.names.len()).saturating_sub(outer);
            if own == 0 {
                reqs.extend(of_c.iter().map(|(g, gt, n)| (*g, gt.clone(), at, *n, None)));
                continue;
            }
            generic_closures = true;
            let params = (0..outer as u32).map(|k| cx.ty.intern(TyKind::Param(k)));
            let params: Vec<TyId> = params.collect();
            for (k, a) in
                (margs.iter()).filter(|(k, a)| k == crate::generic_fns::CALL && a.len() == own)
            {
                let args = [&params[..], a].concat();
                for (g, gt, need) in of_c {
                    let from = is_name(*g).then(|| ((k.clone(), a.clone()), (*c, *g, gt.clone())));
                    let gt = gt.iter().map(|t| cx.subst(*t, &args)).collect();
                    reqs.push((*g, gt, at, *need, from));
                }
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
            let lists: Vec<(Vec<TyId>, Option<MethodArgs>)> = match own {
                0 => vec![(args.clone(), None)],
                n => {
                    let full = cx.fn_info(*m).name.clone();
                    let name = full.rsplit(['.', ':']).next().unwrap_or(&full).to_string();
                    (margs.iter())
                        .filter(|(k, a)| *k == name && a.len() == n)
                        .map(|(k, a)| {
                            let of = (k.clone(), a.clone());
                            ([args.clone(), a.clone()].concat(), Some(of))
                        })
                        .collect()
                }
            };
            for (g, gt, need) in needs.get(m).into_iter().flatten() {
                for (args, of) in &lists {
                    let Some(bits) = crate::inst_sites::carry_guard(cx, *need, args, 0) else {
                        continue;
                    };
                    let step = (*m, *g, gt.clone());
                    let from = of.clone().filter(|_| is_name(*g)).map(|of| (of, step));
                    let gt: Option<Vec<TyId>> =
                        gt.iter().map(|t| instantiate(cx, *t, args)).collect();
                    if let Some(gt) = gt {
                        reqs.push((*g, gt, *span, bits, from));
                    }
                }
            }
        }
        let mut grew = false;
        for (g, gt, span, bits, from) in reqs {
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
            } else if let Some(k) = names.get((u32::MAX - g.0) as usize) {
                let m = (k.clone(), gt);
                if !margs.contains(&m) && lineage.takes(cx, &m, from) {
                    margs.push(m);
                    rounds.again(&readers);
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
    for n in needs.values_mut() {
        n.retain(|(g, ..)| names.get((u32::MAX - g.0) as usize).is_none());
    }
    needs.retain(|_, n| !n.is_empty());
    // Only a method some class's vtable or some interface implementation holds is dispatched
    // to, or an interface's default one (a need may also be a class's, from a field
    // initializer, or a method only ever called directly, as `expect(x).toEqual` and `Map`'s
    // comparison are): only then can the types bodies mention add instances. And a generic
    // closure, which runs at the type arguments of calls anywhere.
    let method_needs = generic_closures || {
        use crate::defs::{DefInfo, FnKind};
        let mut targets: Option<FxHashSet<DefId>> = None;
        (needs.keys()).any(|d| match cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(f)) if f.kind == FnKind::IfaceDefault => true,
            Some(DefInfo::Fn(f)) if f.kind == FnKind::Method => {
                (targets.get_or_insert_with(|| dispatch_targets(cx))).contains(d)
                    || runs_by_name(cx, *d)
            }
            _ => false,
        })
    };
    (found, method_needs, needs)
}

/// How many type parameters definition `d` has, which a closure it makes has before its own: a
/// function's, or a class's for a field's initializer.
fn params_around(cx: &Ctx, d: DefId) -> usize {
    match cx.info.get(d.0 as usize) {
        Some(crate::defs::DefInfo::Fn(f)) => f.generics.names.len(),
        Some(crate::defs::DefInfo::Adt(a)) => a.generics.names.len(),
        _ => 0,
    }
}

/// May a dynamic value run method `d` by name, one of a class of the program's (`crate::named_calls`)?
/// Not asked in a check nothing lowers: what [`add_named`] would ask for reports nothing, so only the
/// program needs it.
fn runs_by_name(cx: &Ctx, d: DefId) -> bool {
    !cx.lazy.check_only
        && !super::plain_data::of_std(cx, d)
        && crate::glue_reach::members_by_name(cx)
}

/// Adds the instances that the methods of the program's dynamic values need to `found`, where nothing can
/// keep them from being generated: whether the program calls one by name isn't known.
fn add_named(
    cx: &mut Ctx,
    uses: &[(DefId, crate::inst_sites::Uses)],
    needs: &Needs,
    found: &mut Vec<Instance>,
    sites: &mut FxHashMap<(DefId, Vec<TyId>), Vec<Span>>,
) {
    if !needs.keys().any(|d| runs_by_name(cx, *d)) {
        return;
    }
    let mut plain = FxHashSet::default();
    crate::named_calls::each_converted(cx, uses, |cx, m, args| {
        if !runs_by_name(cx, m) {
            return;
        }
        for (g, gt, need) in needs.get(&m).into_iter().flatten() {
            let gt: Option<Vec<TyId>> = gt.iter().map(|t| instantiate(cx, *t, args)).collect();
            let Some(gt) = gt.filter(|gt| !sites.contains_key(&(*g, gt.clone()))) else {
                continue;
            };
            if crate::inst_sites::carry_guard(cx, *need, args, 0).is_some()
                && super::plain_data::never_fails(cx, *g, &gt, &mut plain)
            {
                let at = cx.def_spans[m.0 as usize];
                sites.insert((*g, gt.clone()), vec![at]);
                found.push((*g, gt, at));
            }
        }
    });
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
