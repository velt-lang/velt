//! Conversions of an `any`, `unknown` or `object` to an interface type (`Intrinsic::AnyTo`) whose
//! generic method the program calls through interface values, when a subclass of a class
//! implementing the interface overrides that method (#943): the conversion uses the table of the
//! type the value was given to the `any` as, so a `Base` holding a `Sub` would run `Base`'s
//! method. Reported at the conversion, as that of a class value is
//! (`body::expr::iface_call` `check_generic_override_dyn`).
//!
//! Conversions are found in function bodies, the initializers of module constants and static
//! fields, and those of fields. One whose target is still a type parameter's (`u as T` in
//! `conv<T>`) is carried, like `generic_override_sites::check` carries calls through type
//! parameters, to every site that instantiates its definition (substituted, through the generic
//! definitions in between, with a worklist), and reported at a site where the target has become
//! such an interface. The sites are calls, function values, `new` and literals (also of the
//! constructor), closures, a class's `extends` clause (its base's initializers and constructor),
//! and a generic interface method called through an interface value or a bound (the method of
//! each implementing class).
//!
//! The same carrying gives the interfaces an object literal held by an `any` may be converted to
//! at run time ([`instantiated_conversions`], `object_ifaces.rs`, #1909).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::visit_ref as visit;

mod added_defines;
pub(crate) use added_defines::added_define_values;
mod casts;
mod scan;
pub(crate) use scan::Code;
pub(crate) mod key_sources;
pub(crate) mod taken;
pub(crate) use casts::{held_outside_casts, instantiated_casts};
pub(crate) use key_sources::{conversions_and_keys, KeySources};

/// A unit of code and what it holds: its conversions (target type, where), the definitions it
/// instantiates (with their type arguments, none for a closure, which shares the unit's), and
/// its calls of generic interface methods through a bound (the receiver's type, the interface,
/// the slot, where).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Unit {
    convs: Vec<(TyId, Span)>,
    /// The conversions of a typed value through `any` (`v as X`, `a as A & B`): the value's
    /// type, the target and where the value is ([`instantiated_casts`]).
    casts: Vec<(TyId, TyId, Span)>,
    /// The types of the values converted to `any`: a function in one (also in its fields,
    /// elements and options) converts the arguments of a call through `any` to its parameter
    /// types ([`instantiated_conversions`]).
    held: Vec<TyId>,
    sites: Vec<(DefId, Vec<TyId>, Span)>,
    bounds: Vec<(TyId, DefId, u32, Span)>,
    /// The types of the values `Object.defineProperty` of a dynamic value is given (std's
    /// `addedDefine`, `body::expr::added_props`) before their conversion to `any`, with the
    /// type of the descriptor's `value` and where ([`added_define_values`]).
    defines: Vec<(TyId, Option<TyId>, Span)>,
    /// The keys written through `any` (`Intrinsic::AnySet`), `None` for one computed at run time
    /// ([`conversions_and_keys`]).
    written: Vec<Option<String>>,
}

/// The sites instantiating each definition: the unit they are in, the type arguments, where.
type Callers = FxHashMap<DefId, Vec<(DefId, Vec<TyId>, Span)>>;

/// The checks of generic methods reached through interface tables that need every
/// instantiation: which interfaces a call through a bound reaches (module docs), the adapters
/// (`generic_override_sites::check_adapters`), and the conversions of dynamic values.
pub(crate) fn check(cx: &mut Ctx) {
    let bound_calls = !cx.generic_called.on_params.is_empty();
    let overrides = !cx.generic_overrides.is_empty();
    if !bound_calls && !overrides {
        crate::generic_override_sites::check_adapters(cx);
        return;
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    // A generic method called through a bound runs the method of the type the bound's parameter
    // is given; it goes through the interface's table only where that is an interface value.
    let mut names: Vec<String> = vec![];
    let mut calls = vec![];
    for (d, u) in &units {
        for (recv, iface, slot, span) in &u.bounds {
            let m = cx.iface(*iface).and_then(|i| i.methods.get(*slot as usize));
            if let Some(m) = m.filter(|m| !m.generics.names.is_empty()) {
                names.push(m.name.clone());
                calls.push((*d, *recv, names.len() - 1, *span));
            }
        }
    }
    carry(cx, &callers, calls, &mut |cx, t, k, _| {
        if let TyKind::Dyn(i, _) = cx.ty.kind(t) {
            let call = (*i, names[k].clone());
            cx.generic_called.on.insert(call);
        }
    });
    crate::generic_override_sites::check_adapters(cx);
    if !overrides {
        return;
    }
    let mut reported: FxHashSet<Span> = FxHashSet::default();
    let mut checked: FxHashSet<(TyId, Span)> = FxHashSet::default();
    let convs = (units.iter())
        .flat_map(|(d, u)| u.convs.iter().map(move |(t, span)| (*d, *t, 0, *span)))
        .collect();
    carry(cx, &callers, convs, &mut |cx, t, _, span| {
        report(cx, t, span, &mut reported, &mut checked)
    });
}

/// The targets of the conversions of dynamic values (`Intrinsic::AnyTo`) to interfaces written
/// with type parameters that an object converted to `any` may fill, as each site instantiating
/// their definitions makes them (substituted, through the generic definitions in between): the
/// interfaces such a conversion reaches at run time (`object_ifaces::make_dynamic_object_impls`,
/// #1909).
pub(crate) fn instantiated_conversions(cx: &mut Ctx) -> Vec<TyId> {
    // A program whose generic recursion grows without end is reported later
    // (`instantiation_cycles`): carrying targets around its cycles would only multiply the work
    // up to `MAX_DEPTH`, before the same errors.
    if crate::instantiation_cycles::has_growing_cycle(cx) {
        return vec![];
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    let mut convs: Vec<(DefId, TyId, usize, Span)> = (units.iter())
        .flat_map(|(d, u)| u.convs.iter().map(move |(t, span)| (*d, *t, 0, *span)))
        .collect();
    for (d, u) in &units {
        for &t in &u.held {
            if !cx.has_type_params(t) {
                continue;
            }
            let params = fn_params_in(cx, t);
            convs.extend(params.into_iter().map(|p| (*d, p, 0, Span::DUMMY)));
        }
    }
    convs.retain(|(_, t, ..)| cx.may_fill_generic(*t));
    let mut out = vec![];
    carry(cx, &callers, convs, &mut |_, t, _, _| out.push(t));
    out.sort_unstable_by_key(|t| t.0);
    out.dedup();
    out
}

/// The types of the values the program converts to `any` (`ToDyn`), as each site instantiating
/// their definitions makes them (substituted, through the generic definitions in between), with
/// no type parameters left (`throws::any_calls`). The standard library's conversions count only
/// for what the program gives its type parameters: its own values held as `any` are its own.
pub(crate) fn held_types(cx: &mut Ctx) -> Vec<TyId> {
    held_types_but(cx, &FxHashSet::default())
}

/// [`held_types`] but for the conversions in the functions `but`.
pub(crate) fn held_types_but(cx: &mut Ctx, but: &FxHashSet<DefId>) -> Vec<TyId> {
    let units = collect(cx);
    let callers = callers_of(&units);
    let mut start: Vec<(DefId, TyId, usize, Span)> = vec![];
    for (d, u) in units.iter().filter(|(d, _)| !but.contains(d)) {
        let std = std_def(cx, *d);
        for &t in &u.held {
            if !std || cx.has_type_params(t) {
                start.push((*d, t, 0, Span::DUMMY));
            }
        }
    }
    let mut out = vec![];
    carry(cx, &callers, start, &mut |_, t, _, _| out.push(t));
    out.sort_unstable_by_key(|t| t.0);
    out.dedup();
    out
}

/// Is `d` (a function, a type or a module constant; a unit) defined in the standard library?
pub(crate) fn std_def(cx: &Ctx, d: DefId) -> bool {
    let module = match cx.info.get(d.0 as usize) {
        Some(DefInfo::Fn(f)) => f.module,
        Some(DefInfo::Adt(a)) => a.module,
        Some(DefInfo::Global(g)) => g.module,
        _ => return false,
    };
    cx.modules.get(module).is_some_and(|m| m.is_std)
}

/// The parameter types of the functions in a value of type `t`: itself, its options, elements
/// and map values, and the fields of an object type (with its arguments).
fn fn_params_in(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let mut out = vec![];
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut todo = vec![t];
    while let Some(t) = todo.pop() {
        if !seen.insert(t) || seen.len() > 4096 {
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::FnPtr { params, .. } => out.extend(params),
            TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
            TyKind::Map(_, v) => todo.push(v),
            TyKind::Adt(d, args) if cx.is_object_type(t) => {
                let fields: Vec<TyId> = (cx.adt(d).into_iter())
                    .flat_map(|a| a.fields.iter().map(|f| f.ty))
                    .collect();
                for f in fields {
                    todo.push(match args.is_empty() {
                        true => f,
                        false => cx.subst(f, &args),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// The targets of the conversions of dynamic values (`Intrinsic::AnyTo`) written with type
/// parameters that `keep` selects, as each site instantiating their definitions makes them
/// (substituted, through the generic definitions in between): the function types among their
/// members that lowering converts to at run time (`dynamic_fn_views`, #1935).
pub(crate) fn instantiated_targets(
    cx: &mut Ctx,
    keep: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
) -> Vec<TyId> {
    // Reported later, as in `instantiated_conversions`.
    if crate::instantiation_cycles::has_growing_cycle(cx) {
        return vec![];
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    let mut convs = vec![];
    for (d, u) in &units {
        for (t, span) in &u.convs {
            if cx.has_type_params(*t) && keep(cx, *t) {
                convs.push((*d, *t, 0, *span));
            }
        }
    }
    let mut out = vec![];
    carry(cx, &callers, convs, &mut |_, t, _, _| out.push(t));
    out.sort_unstable_by_key(|t| t.0);
    out.dedup();
    out
}

/// `e` out of its conversions to dynamic types.
fn unwrap_to_dyn(mut e: &Expr) -> &Expr {
    while let E::ToDyn { expr, .. } = &e.kind {
        e = expr;
    }
    e
}

/// The sites instantiating each definition, in `units`.
fn callers_of(units: &[(DefId, Unit)]) -> Callers {
    let mut callers: Callers = FxHashMap::default();
    for (d, u) in units {
        for (g, targs, span) in &u.sites {
            callers
                .entry(*g)
                .or_default()
                .push((*d, targs.clone(), *span));
        }
    }
    callers
}

/// Carries each of `start` (a unit, a type in its terms, a tag, where) to the sites instantiating
/// the unit, substituted, through the generic definitions in between, with a worklist; `done`
/// gets each one once it has no type parameters, with the tag and the site.
fn carry(
    cx: &mut Ctx,
    callers: &Callers,
    start: Vec<(DefId, TyId, usize, Span)>,
    done: &mut dyn FnMut(&mut Ctx, TyId, usize, Span),
) {
    let mut needs: FxHashMap<DefId, FxHashSet<(TyId, usize)>> = FxHashMap::default();
    let mut work: Vec<(DefId, TyId, usize)> = vec![];
    for (d, t, k, span) in start {
        match cx.has_type_params(t) {
            true if needs.entry(d).or_default().insert((t, k)) => work.push((d, t, k)),
            true => {}
            false => done(cx, t, k, span),
        }
    }
    while let Some((g, t, k)) = work.pop() {
        let Some(sites) = callers.get(&g) else {
            continue;
        };
        for (me, targs, span) in sites {
            let s = match targs.is_empty() {
                true => t,
                false => cx.subst(t, targs),
            };
            if !cx.has_type_params(s) {
                done(cx, s, k, *span);
            } else if depth(cx, s, 0) <= MAX_DEPTH && needs.entry(*me).or_default().insert((s, k)) {
                // A target that grows at each instantiation (`conv<T[]>` in `conv<T>`) is the
                // instantiation cycle `instantiation_cycles` reports: bounded here.
                work.push((*me, s, k));
            }
        }
    }
}

/// How deeply a carried target may nest types ([`check_any_ifaces`]).
const MAX_DEPTH: u32 = 12;

/// How deeply `t` nests types, an object type through its fields (bounded by `MAX_DEPTH + 1`).
fn depth(cx: &mut Ctx, t: TyId, d: u32) -> u32 {
    if d > MAX_DEPTH {
        return d;
    }
    let mut kids = crate::types::children(cx.ty.kind(t));
    // An object type's fields are in its definition (`{ value: T }` grows as `{ value: { value:
    // T } }`, the one level each, in a call a primitive guard allows, #1251).
    if let TyKind::Adt(o, args) = cx.ty.kind(t).clone() {
        if cx.is_object_type(t) {
            let fields: Vec<TyId> = (cx.adt(o).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| f.ty))
                .collect();
            kids.extend(fields.into_iter().map(|f| match args.is_empty() {
                true => f,
                false => cx.subst(f, &args),
            }));
        }
    }
    let mut most = d;
    for c in kids {
        most = most.max(depth(cx, c, d + 1));
        if most > MAX_DEPTH {
            break;
        }
    }
    most
}

/// The code of each definition of `cx`, for std's unit to keep.
pub(crate) fn codes(cx: &Ctx) -> Vec<Option<Code>> {
    let scan = scan::Scan::of(cx);
    (0..cx.info.len()).map(|i| scan.code(cx, i)).collect()
}

/// The units of the program: each function, each module constant's initializer and each type's
/// field initializers (keyed by the type, which `new` and literals instantiate).
fn collect(cx: &mut Ctx) -> Vec<(DefId, Unit)> {
    // In a check by units, std's code the program has (`lazy_std::walks`), and the classes of
    // the modules it loads (`lazy_std::defs_of`): the rest never runs for the program, as lazy
    // std doesn't load it, and reading a definition of std's unit decodes it.
    crate::body::lazy_std::prepare_walk(cx);
    let ctors: FxHashMap<DefId, DefId> =
        (crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT))
            .into_iter()
            .filter_map(|i| {
                let d = DefId(i as u32);
                let ctor = cx.adt(d)?.ctor?;
                Some((d, ctor))
            })
            .collect();
    // The code of each: what it says of the program's classes is added to its unit below.
    // Read in place (a finished unit's, in a check by units, is never written).
    let scan = scan::Scan::of(cx);
    let walked = crate::body::lazy_std::walked(cx, cx.info.len().max(cx.defs.len()));
    let mut codes: Vec<(DefId, Code)> = vec![];
    let mut later: Vec<(DefId, Code)> = vec![];
    for &i in &walked {
        let d = DefId(i as u32);
        if let Some(code) = scan.code(cx, i) {
            // A module constant (or a static field) whose initializer is not moved to `defs`
            // yet comes after the bodies.
            let moved = cx.is_std_code(d) || cx.defs.get(i).is_some_and(|d| d.is_some());
            let to = if moved { &mut codes } else { &mut later };
            to.push((d, code));
            continue;
        }
        if i >= cx.info.len() || cx.kind_of(i) != crate::units::kind::ADT {
            continue;
        }
        let DefInfo::Adt(a) = &cx.info[i] else {
            continue;
        };
        let mut code = Code::default();
        let start = a.own_fields_start;
        let own = a.fields[start..].iter().filter_map(|x| x.default.as_ref());
        let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
        for e in own.chain(redefined) {
            visit::exprs_in(e, &mut |e| code.expr(&scan, e));
        }
        later.push((d, code));
    }
    codes.append(&mut later);
    // A generic interface method called through an interface value or a bound may run the
    // method of each class implementing it.
    let mut iface_calls: Vec<(usize, scan::IfaceCall)> = vec![];
    // Each instance of a generic class or struct made, in unit `.0`.
    let mut made: Vec<(usize, DefId, Vec<TyId>, Span)> = vec![];
    let mut virtuals: Vec<(TyId, u32)> = vec![];
    let mut out: Vec<(DefId, Unit)> = vec![];
    for (d, code) in codes {
        let (at, mut u) = (out.len(), code.unit);
        for &n in &code.made {
            let (c, targs, span) = u.sites[n].clone();
            made.push((at, c, targs, span));
        }
        // An instance's constructor runs with its arguments.
        for &n in code.made.iter().rev() {
            let (c, targs, span) = u.sites[n].clone();
            if let Some(ctor) = ctors.get(&c) {
                u.sites.insert(n + 1, (*ctor, targs, span));
            }
        }
        iface_calls.extend(code.iface_calls.into_iter().map(|c| (at, c)));
        virtuals.extend(code.virtuals);
        out.push((d, u));
    }
    // The names of the methods called through a vtable, an interface table or a bound: what an
    // instance's methods may be called as later.
    let mut dispatched: FxHashSet<String> = FxHashSet::default();
    for (_, c) in &iface_calls {
        if let Some(m) = cx
            .iface(c.iface)
            .and_then(|i| i.methods.get(c.slot as usize))
        {
            dispatched.insert(m.name.clone());
        }
    }
    for (ty, slot) in virtuals {
        let Some((c, _)) = cx.class_of(ty) else {
            continue;
        };
        let names = cx.vslots_of(c).into_iter().flatten();
        dispatched.extend(names.filter(|(_, s)| **s == slot).map(|(n, _)| n.clone()));
    }
    for (at, c) in iface_calls {
        let sites = iface_sites(cx, c.iface, c.slot, &c.iface_args, &c.margs);
        let u = &mut out[at].1;
        u.sites
            .extend(sites.into_iter().map(|(m, targs)| (m, targs, c.span)));
    }
    // An instance made is what its methods run on, whichever way they are called (directly,
    // through a vtable or an interface table): each method of the class and of its bases is
    // instantiated with the instance's arguments, mapped to the method's class.
    for (at, c, targs, span) in made {
        let sites = class_method_sites(cx, c, &targs, &dispatched);
        let u = &mut out[at].1;
        u.sites
            .extend(sites.into_iter().map(|(m, targs)| (m, targs, span)));
    }
    // A class extending a generic class instantiates its initializers, constructor and methods
    // (and what they call) with the `extends` clause's arguments.
    for (d, u) in out.iter_mut() {
        let d = *d;
        let Some(TyKind::Adt(h, hargs)) = cx.adt(d).and_then(|a| a.base).map(|b| cx.ty.kind(b))
        else {
            continue;
        };
        let (h, hargs) = (*h, hargs.clone());
        if hargs.is_empty() {
            continue;
        }
        let span = cx.adt(d).map_or(Span::DUMMY, |a| a.span);
        let mut sites = vec![(h, hargs.clone())];
        if let Some(c) = ctors.get(&h) {
            sites.push((*c, hargs.clone()));
        }
        sites.extend(class_method_sites(cx, h, &hargs, &dispatched));
        u.sites
            .extend(sites.into_iter().map(|(m, targs)| (m, targs, span)));
    }
    out
}

/// The arguments of class `owner` that the class type `ty` is or extends: `ty`'s arguments mapped
/// through the `extends` clauses up to it.
fn args_at(cx: &mut Ctx, ty: TyId, owner: DefId) -> Option<Vec<TyId>> {
    let mut cur = ty;
    for _ in 0..64 {
        let TyKind::Adt(d, args) = cx.ty.kind(cur).clone() else {
            return None;
        };
        if d == owner {
            return Some(args);
        }
        let base = cx.adt(d)?.base?;
        cur = cx.subst(base, &args);
    }
    None
}

/// The type arguments method `m` runs with on an instance of class type `ty`: those of its class
/// (`args_at`), then `own`, or `error` for its own type parameters without `own`.
fn method_args(cx: &mut Ctx, ty: TyId, m: DefId, own: Option<&[TyId]>) -> Option<Vec<TyId>> {
    let f = cx.try_fn(m)?;
    let (owner, n) = (f.owner?, f.generics.len());
    let mut targs = args_at(cx, ty, owner)?;
    match own {
        Some(own) => targs.extend(own.iter().copied()),
        None => targs.resize(n.max(targs.len()), cx.ty.error),
    }
    Some(targs)
}

/// The methods of class `c` and of its bases named in `dispatched` (those called through a
/// table, which direct calls don't instantiate), instantiated for an instance of `c<args>`.
fn class_method_sites(
    cx: &mut Ctx,
    c: DefId,
    args: &[TyId],
    dispatched: &FxHashSet<String>,
) -> Vec<(DefId, Vec<TyId>)> {
    let ty = cx.ty.intern(TyKind::Adt(c, args.to_vec()));
    let mut methods = vec![];
    let mut cur = Some(c);
    for _ in 0..64 {
        let Some(d) = cur else { break };
        let Some(a) = cx.adt(d) else { break };
        let mut own: Vec<DefId> = (a.methods.iter())
            .filter(|(name, m)| !m.is_static && dispatched.contains(*name))
            .map(|(_, m)| m.def)
            .collect();
        own.sort_unstable_by_key(|m| m.0);
        methods.extend(own);
        cur = match a.base.map(|b| cx.ty.kind(b)) {
            Some(TyKind::Adt(b, _)) => Some(*b),
            _ => None,
        };
    }
    methods.dedup();
    let mut out = vec![];
    for m in methods {
        if let Some(targs) = method_args(cx, ty, m, None).filter(|t| !t.is_empty()) {
            out.push((m, targs));
        }
    }
    out
}

/// The methods a call of generic slot `slot` of `iface<iargs>` with own type arguments `margs`
/// may run: that of each class implementing the interface (which may be inherited from a base
/// class), with the type arguments of the method's class the interface's arguments give
/// (`error` for the others), then `margs`.
fn iface_sites(
    cx: &mut Ctx,
    iface: DefId,
    slot: u32,
    iargs: &[TyId],
    margs: &[TyId],
) -> Vec<(DefId, Vec<TyId>)> {
    let impls: Vec<_> = (cx.impls.iter())
        .filter(|i| i.iface == iface)
        .map(|i| {
            (
                i.methods.get(slot as usize).copied(),
                i.generics,
                i.iface_args.clone(),
                i.ty,
            )
        })
        .collect();
    let mut out = vec![];
    for (m, n, pattern, pattern_ty) in impls {
        let Some(m) = m else { continue };
        let mut slots = vec![None; n as usize];
        for (p, a) in pattern.iter().zip(iargs) {
            cx.match_ty(*p, *a, &mut slots);
        }
        let error = cx.ty.error;
        let targs: Vec<TyId> = slots.into_iter().map(|s| s.unwrap_or(error)).collect();
        let ty = cx.subst(pattern_ty, &targs);
        // Not a class's method (a generic closure's): its implementation's arguments.
        let targs = match method_args(cx, ty, m, Some(margs)) {
            Some(t) => t,
            None => [targs.as_slice(), margs].concat(),
        };
        if !targs.is_empty() {
            out.push((m, targs));
        }
    }
    out
}

/// Reports the conversion to the concrete type `ty` at `span` if it reaches an interface whose
/// generic method is overridden below an implementing class (once per place).
fn report(
    cx: &mut Ctx,
    ty: TyId,
    span: Span,
    reported: &mut FxHashSet<Span>,
    checked: &mut FxHashSet<(TyId, Span)>,
) {
    if !checked.insert((ty, span)) {
        return;
    }
    let mut ifaces = vec![];
    cx.ty.visit(ty, &mut |k| {
        if let TyKind::Dyn(i, _) = k {
            ifaces.push(*i);
        }
    });
    if let Some(d) = ifaces.into_iter().find_map(|i| overridden(cx, i, span)) {
        if reported.insert(span) {
            cx.error(d);
        }
    }
}

/// The error for a conversion of a dynamic value to `iface`, if one of its generic methods
/// called through interface values is overridden below an implementing class.
fn overridden(cx: &Ctx, iface: DefId, span: Span) -> Option<Diagnostic> {
    let i = cx.iface(iface)?;
    for m in i.methods.iter().filter(|m| !m.generics.names.is_empty()) {
        if !cx.generic_called.reaches(iface, &m.name) {
            continue;
        }
        for imp in cx.impls.iter().filter(|x| x.iface == iface) {
            let Some((c, _)) = cx.class_of(imp.ty) else {
                continue;
            };
            let below = (cx.generic_overrides.iter())
                .find(|(s, key)| *key == m.name && *s != c && cx.class_extends(*s, c));
            let Some((sub, _)) = below else { continue };
            let name = |d: DefId| cx.adt(d).map(|a| a.name.clone()).unwrap_or_default();
            let (cn, sn, iname, key) = (name(c), name(*sub), i.name.clone(), &m.name);
            return Some(
                Diagnostic::error(
                    format!("generic method `{key}` is overridden in `{sn}`, so a dynamic value converted to `{iname}` would need dynamic dispatch"),
                    span,
                )
                .with_note(format!("the conversion runs the methods of the type the value had when it became `any`, `unknown` or `object`: a `{cn}` holding a `{sn}` would run `{cn}`'s `{key}`"))
                .with_note(format!("generic methods are dispatched statically: convert the class instance to `{iname}` before it becomes dynamic, or make the method non-generic")),
            );
        }
    }
    None
}
