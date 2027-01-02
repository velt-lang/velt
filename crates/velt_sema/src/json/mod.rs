//! What `JSON.stringify` / `JSON.parse<T>` can be generated for (after all bodies): numbers,
//! `bool`, `string`, arrays, `T | null`, C-like enums, unions (stringify only), structs / classes
//! / object literals whose fields are all public and serializable, and the prelude's `JsonValue`.
//! `JSON.stringify` writes `private` fields (as Node does) and skips ES private fields (`#x`);
//! decoding cannot set either. A type holding a std type's private field has no JSON form at
//! all: std types keep runtime handles (pointers) there, and decoding one from untrusted input
//! would forge it. A class with a private
//! or protected constructor can be written but not decoded: decoding fills the fields without
//! running a constructor, which would bypass the class's factories and their checks. The intrinsics sit in generic prelude code
//! (`JSON.stringify<T>`), so a requirement on a type parameter propagates to every caller (and
//! from a closure to its enclosing function) until it meets a concrete type, which is checked at
//! that call site. A method dispatched dynamically has no call with type arguments: a base class's
//! (vtable) methods have their requirements instantiated wherever their class type is mentioned,
//! an interface implementation's only when the program converts a value through it
//! ([`crate::dispatch::Converted`]). A call through a type parameter's bound (`Need::Bound`) and
//! a value converted to `any` (`Need::ToAny`) are needs on a type, resolved where it is concrete. The fixed point revisits only the functions whose callees'
//! requirements grew ([`crate::dispatch::Rounds`]).
//!
//! The same propagation carries how generic code looks at its values for
//! [`crate::object_copies`]: `console.log` and `===` on a type parameter (std's `indexOf` and
//! `includes`, a user's `eq<T>`) look at whatever type each call instantiates it with. `new C<A>` is
//! such a call, of the constructor and of the field initializers of `C` and its base classes,
//! which are a unit of their own, keyed by the class ([`crate::inst_sites`]), as a module
//! constant's initializer is.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::dispatch::{add_work, instantiate, Converted, Dispatch, Pass, Rounds};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::inst_sites::{carry_guard, constructed, guards_of, ParamCall};
use crate::object_copies::Seen;

pub(crate) mod handles;
mod identity;
mod uses;

use uses::{uses_of, PARSE_TOP};

/// What a function needs of a type: a JSON form (`true`: decoded by `JSON.parse`), or a look
/// at its values ([`crate::object_copies`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Need {
    Json(bool),
    Seen(Seen),
    /// Read without a lock (printed, formatted, converted to `any`): no `Mutex` or `RwLock`
    /// may be in it. Recorded only for a type parameter; concrete types are checked where
    /// they are read (`Ctx::holds_lock`).
    NoLock,
    /// A use a C pointer (`Ptr<T>`, #3094) can't have, or a pointee C can't point at. Recorded
    /// only for a type parameter; concrete types are refused where they are used
    /// (`FnCx::reject_ptr_text`, `FnCx::reject_ptr_dynamic`, `Ctx::ptr_type_written`).
    NoPtr(PtrUse),
    /// A call of slot `1` of interface `0` through a type parameter's bound
    /// (`Callee::ParamMethod`), on a receiver of this type: where the type is concrete, the
    /// method that runs is known, and what it needs is the caller's
    /// (`crate::dispatch::Converted`: no dispatch makes that method reachable).
    Bound(DefId, u32),
    /// Converted to a dynamic type (`any`, `unknown`, `object`, `Function`), which calls methods
    /// by name: where the type is concrete, every method of the classes and structs in it is
    /// reachable, and what they need is the converting function's.
    ToAny,
    /// The keys a `Set` or `Map` is filled with as it is made (`new Set(values)`): copies of one object are
    /// different ones (`crate::object_copies::filled`).
    Filled,
}

/// How generic code uses a type parameter that must not be a C pointer ([`Need::NoPtr`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PtrUse {
    /// Converted to `any`, `unknown`, `object` or an interface.
    ToDyn,
    /// Converted to text (`String(x)`, a template literal part), also as an element (`${[x]}`).
    ToText,
    /// Converted from `any` or `unknown` (`a as T`).
    FromDyn,
    /// The pointee of a `Ptr<T>`: what it is instantiated with must be a type C points at.
    Pointee,
    /// Read or written through a pointer (`Ptr.read<S>`, `Ptr.write<S>`): what it is
    /// instantiated with must be a type whose layout is C's (`Ctx::c_memory_refused`).
    Memory,
    /// The elements of an array whose bytes C reads or writes (`lendArray`): numbers, or structs
    /// of them (`Ctx::c_bytes_refused`).
    Bytes,
}

/// What a body constructs: the type, its arguments, the span and the guard bits, resolved by
/// [`constructed`] once all bodies are visited.
type News = Vec<(DefId, Vec<TyId>, Span, u64)>;

/// The `Set`s and `Map`s a body makes with values: the class, its type arguments and where.
type Fills = Vec<(DefId, Vec<TyId>, Span)>;

/// JSON-relevant facts of one function body, or of one type's field initializers.
#[derive(Default)]
struct Uses {
    /// Types given to the JSON intrinsics, `console.log` and `===` directly.
    direct: Vec<(TyId, Span, Need)>,
    calls: Vec<(DefId, Vec<TyId>, Span)>,
    /// The guard bits of each of `calls` (`inst_sites::carry_guard`).
    guards: Vec<u64>,
    closures: Vec<DefId>,
    /// Every type the body mentions (expressions and type arguments of calls), with its first
    /// span: the methods of class types among them may be dispatched dynamically.
    types: Vec<(TyId, Span)>,
    /// Those methods, with their class type's arguments and the span of the type.
    dyn_calls: Vec<(DefId, Vec<TyId>, Span)>,
}

impl Uses {
    /// The defs whose requirements this function's requirements are made of.
    fn reads(&self) -> impl Iterator<Item = DefId> + '_ {
        let calls = self.calls.iter().map(|(d, _, _)| *d);
        let dyn_calls = self.dyn_calls.iter().map(|(d, _, _)| *d);
        calls.chain(self.closures.iter().copied()).chain(dyn_calls)
    }

    /// The work of one visit, for [`crate::dispatch::instantiation_work`].
    fn size(&self) -> u64 {
        (self.direct.len() + self.calls.len() + self.closures.len() + self.dyn_calls.len()) as u64
    }
}

/// Types (and whether `JSON.parse` decodes them) a function needs to have a JSON form, with
/// their guard bits (`inst_sites::carry_guard`).
type Needs = FxHashMap<DefId, Vec<(TyId, Need, u64)>>;

/// A finished unit's needs (`units::Summaries`), which a later unit's check
/// starts from.
#[derive(Clone, Default)]
pub(crate) struct JsonNeeds(Needs);

pub(crate) fn check_json_types(cx: &mut Ctx) {
    let (mut uses, mut converted) = collect(cx);
    // A finished unit's conversions (`units::Summaries`), then the unit's own.
    let unit = cx.unit_sums.converted.clone();
    converted.impls.extend(unit.impls);
    if cx.makes_unit() {
        cx.unit_sums.converted = converted.clone();
    }
    let mut dispatch = Dispatch::default();
    dispatch.converted = Some(converted);
    // What `any` reaches: every method, whatever the program converts.
    let mut any_dispatch = Dispatch::default();
    for (_, u) in &mut uses {
        for (t, span) in &u.types {
            for (m, args) in dispatch.targets(cx, *t) {
                u.dyn_calls.push((m, args, *span));
            }
        }
    }
    let reads = uses
        .iter()
        .enumerate()
        .flat_map(|(i, (_, u))| u.reads().map(move |d| (i, d)));
    let std_fns: FxHashSet<DefId> = uses
        .iter()
        .map(|(f, _)| *f)
        .filter(|f| is_std_fn(cx, *f))
        .collect();
    let mut rounds = Rounds::new(uses.len(), reads);
    let mut work = dispatch.work + uses.iter().map(|(_, u)| u.types.len() as u64).sum::<u64>();
    // What a finished unit's functions need (its summary), then the unit's own.
    let mut needs: Needs = cx.unit_sums.json_needs.0.clone();
    let mut checked: FxHashSet<(TyId, Span, Need)> = FxHashSet::default();
    // The types and spans a C pointer rule was reported at (`no_ptr`).
    let mut ptr_reported: FxHashSet<(TyId, Span)> = FxHashSet::default();
    let reported = cx.diags.len();
    while let Some(i) = rounds.pop() {
        let (f, u) = &uses[i];
        work += u.size();
        let mut grew = false;
        let mut reqs = requirements(cx, u, &needs);
        let mut bound: FxHashSet<(TyId, DefId, u32)> = FxHashSet::default();
        let mut k = 0;
        while k < reqs.len() {
            let (t, span, parse, guard) = reqs[k];
            k += 1;
            if cx.ty.mentions_param(t) {
                let n = needs.entry(*f).or_default();
                if !n.contains(&(t, parse, guard)) {
                    n.push((t, parse, guard));
                    grew = true;
                }
            } else if parse == Need::ToAny {
                if bound.insert((t, DefId(u32::MAX), 0)) {
                    for (m, args) in any_dispatch.targets(cx, t) {
                        rounds.read(i, m);
                        let of_m: Vec<(TyId, Need, u64)> =
                            needs.get(&m).into_iter().flatten().copied().collect();
                        for (t2, parse2, need2) in of_m {
                            let Some(g) = carry_guard(cx, need2, &args, guard) else {
                                continue;
                            };
                            if let Some(t2) = instantiate(cx, t2, &args) {
                                reqs.push((t2, span, parse2, g));
                            }
                        }
                    }
                }
            } else if let Need::Bound(iface, slot) = parse {
                // The method a bound call runs at this concrete receiver: what it needs, this
                // function needs (and it is read again when that grows).
                if bound.insert((t, iface, slot)) {
                    let call = ParamCall {
                        recv: t,
                        iface,
                        slot,
                        margs: vec![],
                    };
                    // On an interface value it is a dispatch as any other: what the methods it may
                    // run need is asked where a value is converted to the interface
                    // ([`Converted`]). Not of every instance of an implementing class that some
                    // code names (`Map<string, V>` of a `Set<string>`'s `union`).
                    let dispatched = matches!(cx.ty.kind(t), TyKind::Dyn(..));
                    let runs = (!dispatched).then(|| call.resolve(cx)).flatten();
                    if let Some((m, args)) = runs {
                        rounds.read(i, m);
                        let of_m: Vec<(TyId, Need, u64)> =
                            needs.get(&m).into_iter().flatten().copied().collect();
                        for (t2, parse2, need2) in of_m {
                            let Some(g) = carry_guard(cx, need2, &args, guard) else {
                                continue;
                            };
                            if let Some(t2) = instantiate(cx, t2, &args) {
                                reqs.push((t2, span, parse2, g));
                            }
                        }
                    }
                }
            } else if let Need::Seen(how) = parse {
                // The standard library's own looks at its concrete types (`any` in its proxy
                // code) never see a user's object types, which reach it only as type
                // arguments, nor whether the user's code runs them.
                if !std_fns.contains(f) && checked.insert((t, span, parse)) {
                    cx.object_copies.observe(t, span, how);
                }
            } else if parse == Need::Filled {
                if !std_fns.contains(f) && checked.insert((t, span, parse)) {
                    cx.object_copies.filled.push((t, span));
                }
            } else if parse == Need::NoLock {
                // As a conversion to `any` written with the type itself (`body::expr::dynamic`).
                if checked.insert((t, span, parse)) && cx.holds_visible_lock(t) {
                    let tn = cx.display(t);
                    cx.error(
                        Diagnostic::error(
                            format!("`{tn}` is read here without its lock (printed, formatted or converted to `any` through a type parameter)"),
                            span,
                        )
                        .with_note("a value holding a lock is read only under it (`with`): pass what a callback returns instead"),
                    );
                }
            } else if let Need::NoPtr(how) = parse {
                // Each use is checked, and one at a span is reported: `${x}` of a `T` is both a
                // conversion to `any` and to text, and an array holding a pointer may be the one
                // and not the other.
                if checked.insert((t, span, parse))
                    && !ptr_reported.contains(&(t, span))
                    && no_ptr(cx, t, span, how)
                {
                    ptr_reported.insert((t, span));
                }
            } else if let Need::Json(_) = parse {
                // A type `JSON.parse` decodes: an object type's layout its extensions widen
                // (`collect::extended_layouts`). What it cannot decode is reported by its
                // generator (velt/encoding/json/generate/parse_check.velt).
                if !cx.objects.layouts.families.is_empty() {
                    cx.objects.layouts.parsed.push(t);
                }
            }
        }
        if grew {
            rounds.changed(*f);
        }
    }
    // In source order: the round that finds a requirement depends on how the functions are
    // numbered, which a check by units (std's needs from its summary) does differently.
    sort_by_span(&mut cx.diags[reported..]);
    work += any_dispatch.work;
    add_work(Pass::Json, work);
    if cx.makes_unit() {
        cx.unit_sums.json_needs = JsonNeeds(needs);
    }
}

/// `diags` in the order of their primary spans (a stable sort: one span's keep theirs).
fn sort_by_span(diags: &mut [Diagnostic]) {
    diags.sort_by_key(|d| {
        let first = d.labels.first();
        first.map(|l| (l.span.file.0, l.span.lo, l.span.hi))
    });
}

/// The types a function needs: those it gives the JSON intrinsics, those of the generic
/// functions it calls (substituted), closures it creates and methods the class types it
/// mentions dispatch dynamically to (instantiated with those types' arguments).
fn requirements(cx: &mut Ctx, u: &Uses, needs: &Needs) -> Vec<(TyId, Span, Need, u64)> {
    let mut reqs: Vec<(TyId, Span, Need, u64)> =
        u.direct.iter().map(|(t, s, n)| (*t, *s, *n, 0)).collect();
    for ((d, targs, span), site) in u.calls.iter().zip(&u.guards) {
        for (t, parse, need) in needs.get(d).into_iter().flatten() {
            if let Some(g) = carry_guard(cx, *need, targs, *site) {
                reqs.push((cx.subst(*t, targs), *span, *parse, g));
            }
        }
    }
    for c in &u.closures {
        for (t, parse, need) in needs.get(c).into_iter().flatten() {
            reqs.push((*t, cx.def_spans[c.0 as usize], *parse, *need));
        }
    }
    for (m, args, span) in &u.dyn_calls {
        for (t, parse, need) in needs.get(m).into_iter().flatten() {
            let Some(g) = carry_guard(cx, *need, args, 0) else {
                continue;
            };
            if let Some(t) = instantiate(cx, *t, args) {
                reqs.push((t, *span, *parse, g));
            }
        }
    }
    reqs
}

fn collect(cx: &mut Ctx) -> (Vec<(DefId, Uses)>, Converted) {
    let mut out = vec![];
    // Calls of generated functions look at their type arguments' shapes (`generated_look`).
    // In a check by units, of std's those the program has (`lazy_std::walks`, as
    // `generated::demand` asks), asked before a definition is read (reading decodes it).
    crate::body::lazy_std::prepare_walk(cx);
    let generated: FxHashSet<DefId> = cx.generated_fns().collect();
    // `JSON.parse<T>` calls the generated `parseJsonTop<T>` (velt/encoding/json): its calls
    // decode `T`, which extended layouts need to know (`layouts.parsed`).
    let parsers: FxHashSet<DefId> = generated
        .iter()
        .copied()
        .filter(|d| matches!(&cx.info[d.0 as usize], DefInfo::Fn(f) if f.name.ends_with(PARSE_TOP)))
        .collect();
    // Only a generated function that is given values of its type arguments can look at them
    // (`writeJson<T>(w, value: T)`); one that makes them (`parseJsonTop<T>(text): T`) cannot.
    let lookers: FxHashSet<DefId> = generated
        .iter()
        .copied()
        .filter(|d| match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => f.params.iter().any(|p| cx.ty.mentions_param(p.ty)),
            _ => false,
        })
        .collect();
    // Looks at values matter only for object copies, frozen objects (`object_copies`) and casts
    // that make views only if told from copies (`Views::looked`); most programs have none. By units, std's
    // count only where the program reaches them.
    let looks = crate::object_copies::units_reached::copies_or_freezes(cx)
        || !cx.told_targets().is_empty()
        || cx.casts_records()
        || !cx.objects.frozen_defs.is_empty();
    let copies = cx.object_copies.copies.iter().map(|c| (c.span, c.to));
    let copies = crate::copy_flow::CopyIndex::new(copies);
    let record = cx.prelude_adt("Record");
    let ids = identity::Looks {
        any_impl: cx.any.and_then(|a| a.imp),
        proxy: cx.prelude_adt("Proxy"),
        json_value: cx.prelude_adt("JsonValue"),
        tys: &cx.ty,
        copies: &copies,
        f: DefId(0),
        first: cx.object_copies.dyn_sources.len(),
        sources: vec![],
        keyed: crate::copy_flow::key_readers(cx),
        in_keys: cx.object_copies.in_keys.clone(),
        key_at: FxHashMap::default(),
        listers: identity::listers(cx),
        dyn_looks: vec![],
    };
    let mut walk = Walk {
        ids,
        looks,
        parsers: &parsers,
        lookers: &lookers,
        record,
        converted: Converted::default(),
        asked: FxHashSet::default(),
        fills: vec![],
        fill_literals: vec![],
    };
    // Those of each body, and of each type's or constant's initializers.
    let mut fills: FxHashMap<DefId, Fills> = FxHashMap::default();
    let mut bodies: Vec<(DefId, Uses, News)> = vec![];
    // The closures that pass their arguments on in a rest array (`body/expr/rest_wrappers.rs`),
    // which run only for a function that a check refuses at an instance where the array can't
    // hold one of them (`crate::fn_hiding`).
    let mut rest_branches: FxHashSet<DefId> = FxHashSet::default();
    // The unit's definitions (`crate::units`): a finished unit's come with its summary.
    let (unit, unit_base) = (cx.unit_defs(), cx.unit_base);
    for i in unit {
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let mut u = Uses::default();
        let mut news = vec![];
        let mut seen: FxHashSet<TyId> = FxHashSet::default();
        walk.ids.f = DefId(i as u32);
        // A generic pointee in the signature, which the body may never read (an unused
        // `p: Ptr<T> | null`), is checked at each instance as one in the body is.
        let span = cx.def_spans[i];
        for t in f.params.iter().map(|p| p.ty).chain([f.ret]) {
            if seen.insert(t) {
                pointees(walk.ids.tys, &mut u, t, span);
            }
        }
        let guards = guards_of(walk.ids.tys, &f.body.block);
        crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            let guard = guards.get(&(e as *const Expr)).copied().unwrap_or(0);
            walk.expr(&mut u, &mut news, &mut seen, e, guard);
            if let Some(then) = rest_branch(e) {
                crate::visit_ref::exprs_in(then, &mut |e: &Expr| {
                    if let E::Closure(c) = e.kind {
                        rest_branches.insert(c);
                    }
                });
            }
        });
        if !walk.fills.is_empty() {
            fills.insert(DefId(i as u32), std::mem::take(&mut walk.fills));
        }
        bodies.push((DefId(i as u32), u, news));
    }
    for (d, u, _) in &mut bodies {
        if rest_branches.contains(d) {
            (u.direct).retain(|(_, _, n)| !matches!(n, Need::NoLock | Need::NoPtr(PtrUse::ToDyn)));
        }
    }
    // An initializer has no locals of a function, as a constant's has none (`copy_flow::GLOBAL`).
    walk.ids.f = crate::copy_flow::GLOBAL;
    let mut inits: FxHashMap<DefId, (Uses, News, FxHashSet<TyId>)> = FxHashMap::default();
    let tys = walk.ids.tys;
    // A finished unit's are not read (reading one of its definitions decodes it).
    let keep = |d: DefId| d.0 >= unit_base;
    crate::inst_sites::for_each_init_of(tys, &cx.info, true, &keep, &mut |_, d, e| {
        let (u, news, seen) = inits.entry(d).or_default();
        walk.expr(u, news, seen, e, 0);
        if !walk.fills.is_empty() {
            fills.entry(d).or_default().append(&mut walk.fills);
        }
    });
    let literals = std::mem::take(&mut walk.fill_literals);
    let sources = std::mem::take(&mut walk.ids.sources);
    let converted = std::mem::take(&mut walk.converted);
    let in_keys = std::mem::take(&mut walk.ids.in_keys);
    cx.object_copies.dyn_sources.extend(sources);
    let dyn_looks = std::mem::take(&mut walk.ids.dyn_looks);
    cx.object_copies.dyn_looks.extend(dyn_looks);
    cx.object_copies.in_keys = in_keys;
    cx.object_copies.fill_literals.extend(literals);
    let mut inits: Vec<_> = inits.into_iter().collect();
    inits.sort_by_key(|(d, _)| *d);
    bodies.extend(inits.into_iter().map(|(d, (u, news, _))| (d, u, news)));
    let mut done: FxHashSet<(DefId, Vec<TyId>, u64)> = FxHashSet::default();
    for (d, mut u, news) in bodies {
        done.clear();
        for (c, targs, span) in fills.remove(&d).unwrap_or_default() {
            if let Some(key) = crate::object_copies::filled::key(cx, c, targs) {
                u.direct.push((key, span, Need::Filled));
            }
        }
        for (c, targs, span, guard) in news {
            if done.insert((c, targs.clone(), guard)) {
                for (callee, args) in constructed(cx, c, targs) {
                    // Std's own run on what it is given, which its callers' looks see: `new
                    // Set<T>()` shows nothing of a `T`, though `Set`'s body can hash one.
                    if !is_std_fn(cx, callee) {
                        u.calls.push((callee, args, span));
                        u.guards.push(guard);
                    }
                }
            }
        }
        out.push((d, u));
    }
    (out, converted)
}

/// What `e` is for a function value that takes every argument in a rest array
/// (`Intrinsic::IsRestWrapper`), if it is a test for one.
fn rest_branch(e: &Expr) -> Option<&Expr> {
    let E::If { cond, then, .. } = &e.kind else {
        return None;
    };
    matches!(
        cond.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::IsRestWrapper),
            ..
        }
    )
    .then_some(then)
}

/// One visit of the program's expressions, in [`collect`].
struct Walk<'a> {
    ids: identity::Looks<'a>,
    /// Looks at values matter (`collect`).
    looks: bool,
    parsers: &'a FxHashSet<DefId>,
    lookers: &'a FxHashSet<DefId>,
    /// The prelude's `Record`, whose view from `any` reads each value through it (`uses_of`).
    record: Option<DefId>,
    /// The implementations values are converted to, and the types converted to a dynamic one.
    converted: Converted,
    /// The conversions to `any` that are only asked what they hold ([`uses::asked`]), by address:
    /// noted at the expression that asks, which is visited before them.
    asked: FxHashSet<*const Expr>,
    /// Those of the body, or of the initializers, visited now.
    fills: Fills,
    /// The array literals some of them are made with, by where the `new` is (`object_copies::filled`).
    fill_literals: Vec<(Span, Span, usize)>,
}

impl Walk<'_> {
    /// Notes `e`, if it makes an object of a class with a first argument that may hold more than one value.
    /// (`super(values)` is a call of the constructor, and followed as any other.)
    fn fill(&mut self, e: &Expr) {
        let E::New {
            def,
            type_args,
            args,
        } = &e.kind
        else {
            return;
        };
        let Some(values) = args.first() else {
            return;
        };
        if let E::ArrayLit(xs) = &identity::unshared(values).kind {
            self.fill_literals.push((e.span, values.span, xs.len()));
            if xs.len() < 2 {
                return;
            }
        }
        self.fills.push((*def, type_args.to_vec(), e.span));
    }

    /// Records what `e`, with guard bits `guard`, uses in `u`, and what it constructs in `news`.
    fn expr(
        &mut self,
        u: &mut Uses,
        news: &mut News,
        seen: &mut FxHashSet<TyId>,
        e: &Expr,
        guard: u64,
    ) {
        let calls = u.calls.len();
        if seen.insert(e.ty) {
            u.types.push((e.ty, e.span));
            pointees(self.ids.tys, u, e.ty, e.span);
        }
        // Type arguments of generic calls and of generic functions used as values.
        let targs = match &e.kind {
            E::Call {
                callee: Callee::Def(_, targs),
                ..
            }
            | E::FnRef(_, targs) => targs.as_slice(),
            _ => &[],
        };
        for t in targs {
            if seen.insert(*t) {
                u.types.push((*t, e.span));
                pointees(self.ids.tys, u, *t, e.span);
            }
        }
        if let Some(boxed) = uses::asked(self.ids.tys, e) {
            self.asked.insert(std::ptr::from_ref(boxed));
        }
        if !self.asked.contains(&std::ptr::from_ref(e)) {
            uses_of(self.ids.tys, u, e, self.looks, self.parsers, self.record);
        }
        if self.looks {
            identity::generated_look(self.lookers, e, &mut u.direct);
        }
        if u.calls.len() > calls {
            u.guards.push(guard);
        }
        if let E::New { def, type_args, .. } = &e.kind {
            news.push((*def, type_args.to_vec(), e.span, guard));
        }
        if self.looks {
            self.fill(e);
        }
        match &e.kind {
            E::ToDyn { expr, impl_index } => match Some(*impl_index) == self.ids.any_impl {
                true => u.direct.push((expr.ty, e.span, Need::ToAny)),
                false => {
                    self.converted.impls.insert(*impl_index);
                }
            },
            E::Call {
                callee: Callee::ParamMethod { iface, slot, .. },
                args,
            } => {
                if let Some(r) = args.first() {
                    u.direct.push((r.ty, e.span, Need::Bound(*iface, *slot)));
                }
            }
            _ => {}
        }
        if self.looks {
            self.ids.uses(&mut u.direct, e);
        }
    }
}

/// Reports a type parameter instantiated with a C pointer where generic code uses it as a
/// pointer can't be used, or with a pointee C can't point at ([`PtrUse`]). True if it reported.
fn no_ptr(cx: &mut Ctx, t: TyId, span: Span, how: PtrUse) -> bool {
    let what = match how {
        PtrUse::Pointee => return cx.check_instance_pointee(t, span),
        PtrUse::Memory => return cx.c_memory_refused(t, span),
        PtrUse::Bytes => return cx.c_bytes_refused(t, span),
        PtrUse::ToDyn if cx.ptr_in_dynamic(t) => "converted to `any`",
        PtrUse::FromDyn if cx.ptr_in_view(t) => "converted from `any`",
        PtrUse::ToText if cx.ptr_or_element(t) => "converted to text",
        _ => return false,
    };
    let tn = cx.display(t);
    let msg = match cx.is_ptr_value(t) {
        true => format!("a C pointer (`{tn}`) is {what} here, through a type parameter"),
        false => format!("a `{tn}` is {what} here, through a type parameter: it holds a C pointer"),
    };
    cx.error(Diagnostic::error(msg, span).with_note(
        "a pointer has no dynamic form and no text: `Ptr.addressOf(p)` gives its address",
    ));
    true
}

/// Is `f` a function (or closure) of the standard library, or the initializers of a type or a
/// constant of it?
fn is_std_fn(cx: &Ctx, f: DefId) -> bool {
    let module = match cx.info.get(f.0 as usize) {
        Some(DefInfo::Fn(info)) => info.module,
        Some(DefInfo::Global(g)) => g.module,
        Some(DefInfo::Adt(_)) => return cx.declared_in_std(f),
        _ => return false,
    };
    cx.modules.get(module).is_some_and(|m| m.is_std)
}

/// Records the pointees of generic C pointer types in `t`, checked where they are instantiated.
fn pointees(tys: &crate::types::Types, u: &mut Uses, t: TyId, span: Span) {
    let mut out = vec![];
    Ctx::generic_pointees(tys, t, &mut out);
    for p in out {
        u.direct.push((p, span, Need::NoPtr(PtrUse::Pointee)));
    }
}

impl Ctx<'_> {
    /// Is type definition `d` declared in a std module?
    pub(crate) fn declared_in_std(&self, d: DefId) -> bool {
        self.adt(d).is_some_and(|a| self.scopes[a.module].is_std)
    }
}

// The encoding of a finished unit (`units::codec`): every field and variant, so a new one fails to
// build.
crate::units::codec::tuples! {
    JsonNeeds(needs)
}
crate::units::codec::enums! {
    Need {
        0 => NoLock,
        1 => Json(how),
        2 => Seen(how),
        3 => NoPtr(how),
        4 => Bound(iface, slot),
        5 => ToAny,
        6 => Filled,
    }
    PtrUse {
        0 => ToDyn,
        1 => ToText,
        2 => FromDyn,
        3 => Pointee,
        4 => Memory,
        5 => Bytes,
    }
}
