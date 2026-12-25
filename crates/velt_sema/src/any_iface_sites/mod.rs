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

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::{Diagnostic, Span};

use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, StmtKind as S, TyId, TyKind};
use crate::visit_ref as visit;

mod added_defines;
pub(crate) use added_defines::added_define_values;
pub(crate) use made_classes::made_instances;
mod casts;
mod held_params;
pub(crate) mod key_sources;
mod made_classes;
pub(crate) mod taken;
pub(crate) use casts::{held_outside_casts, instantiated_casts};
pub(crate) use held_params::instantiated_at;
pub(crate) use key_sources::{conversions_and_keys, KeySources};

/// A generic interface method called through an interface value or a bound, in unit `.0`: the
/// interface, the slot, the interface arguments, the method's own type arguments, where.
type IfaceCall = (usize, DefId, u32, Vec<TyId>, Vec<TyId>, Span);

/// A unit of code and what it holds: its conversions (target type, where), the definitions it
/// instantiates (with their type arguments, none for a closure, which shares the unit's), and
/// its calls of generic interface methods through a bound (the receiver's type, the interface,
/// the slot, where).
#[derive(Default)]
struct Unit {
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
    // A call through an interface doesn't tell every type argument of the class it reaches
    // (`iface_sites`: the `K` of a map's walk over its values, which is a `MapWalk<V>`). What such a
    // one is held as is known where the class's instance is made.
    carry(cx, &callers, start, &mut |cx, t, _, _| {
        if !cx.ty.has_error(t) {
            out.push(t);
        }
    });
    out.sort_unstable_by_key(|t| t.0);
    out.dedup();
    out
}

/// Is `d` (a function, a type or a module constant; a unit) defined in the standard library? Not
/// an object type of a shape the program writes too: std's code only met it first.
pub(crate) fn std_def(cx: &Ctx, d: DefId) -> bool {
    let module = match cx.info.get(d.0 as usize) {
        Some(DefInfo::Fn(f)) => f.module,
        Some(DefInfo::Adt(_)) if cx.shared_shapes.contains(&d) => return false,
        Some(DefInfo::Adt(a)) => a.module,
        Some(DefInfo::Global(g)) => g.module,
        _ => return false,
    };
    cx.modules.get(module).is_some_and(|m| m.is_std)
}

impl Ctx<'_> {
    /// `module` has a type of the shape of the anonymous object def `d`, which is there already:
    /// where std's code made it and `module` is the program's, the def, and the twin lowering
    /// sees for it, is the program's too ([`Self::shared_shapes`]).
    pub(crate) fn note_shared_shape(&mut self, d: DefId, module: usize) {
        let std = |cx: &Self, m: usize| cx.modules.get(m).is_some_and(|m| m.is_std);
        if std(self, module) || !self.adt(d).is_some_and(|a| std(self, a.module)) {
            return;
        }
        if self.shared_shapes.insert(d) {
            let readonly = self.readonly_twins.get(&d).map(|t| t.0);
            let twins = [readonly, self.array_twins.get(&d).copied()];
            for t in twins.into_iter().flatten() {
                self.note_shared_shape(t, module);
            }
        }
    }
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
    // A generic interface method called through an interface value or a bound may run the
    // method of each class implementing it: the interface, the slot, the interface arguments,
    // the method's own type arguments.
    let mut iface_calls: Vec<IfaceCall> = vec![];
    // Each instance of a generic class or struct made (`new C<A>`, a literal), in unit `.0`.
    let mut made: Vec<(usize, DefId, Vec<TyId>, Span)> = vec![];
    // The receivers and slots of the calls through class vtables.
    let mut virtuals: Vec<(TyId, u32)> = vec![];
    // std's `addedDefine`, which `Object.defineProperty` of a dynamic value calls on the value
    // held in the block's first temporary (`body::expr::added_props`).
    let added_define = match cx.std_def(&HOOKS[ix::added_define].qualified()) {
        Some(Item::Def(d)) => Some(d),
        _ => None,
    };
    let tys = &cx.ty;
    // A conversion to an interface (`const s: Src = new S()`) is not one to `any`: what is
    // held is only what reaches `any`, `unknown`, `object` or `Function`.
    let dynamic = cx.any.map(|a| [a.any, a.unknown, a.object, a.function]);
    let to_dynamic = move |t: &TyKind| match (t, dynamic) {
        (TyKind::Dyn(d, _), Some(ds)) => ds.contains(d),
        _ => false,
    };
    let mut scan = |at: usize, u: &mut Unit, e: &Expr| match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnySet),
            ..
        } => KeySources::note_write(&mut u.written, e),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } => {
            // A `null` alone (`x!` of a `T | null`, for a `T` that holds one) is converted to no
            // interface and no function (#6916).
            let null = |a: &Expr| matches!(unwrap_to_dyn(a).kind, E::Lit(crate::hir::Lit::Null));
            if !args.first().is_some_and(null) {
                u.convs.push((e.ty, e.span));
            }
            // Its value is in `held` too (the arm below).
            if let [a @ Expr {
                kind: E::ToDyn { expr, .. },
                ..
            }] = args.as_slice()
            {
                if to_dynamic(tys.kind(a.ty)) {
                    u.casts.push((expr.ty, e.ty, a.span));
                }
            }
        }
        E::ToDyn { expr, .. } if to_dynamic(tys.kind(e.ty)) => u.held.push(expr.ty),
        E::Call {
            callee:
                Callee::Dyn {
                    slot,
                    method_type_args,
                },
            args,
        } => {
            if let Some(TyKind::Dyn(i, iargs)) = args.first().map(|a| tys.kind(a.ty)) {
                let call = (
                    at,
                    *i,
                    *slot,
                    iargs.clone(),
                    method_type_args.clone(),
                    e.span,
                );
                iface_calls.push(call);
            }
        }
        E::Call {
            callee:
                Callee::ParamMethod {
                    iface,
                    iface_args,
                    slot,
                    method_type_args,
                },
            args,
        } => {
            let call = (
                at,
                *iface,
                *slot,
                iface_args.clone(),
                method_type_args.clone(),
                e.span,
            );
            iface_calls.push(call);
            if let Some(recv) = args.first() {
                u.bounds.push((recv.ty, *iface, *slot, e.span));
            }
        }
        E::Call {
            callee: Callee::Virtual { slot },
            args,
        } => {
            if let Some(recv) = args.first() {
                virtuals.push((recv.ty, *slot));
            }
        }
        E::Closure(c) => u.sites.push((*c, vec![], e.span)),
        E::Block(b) if added_define.is_some() => {
            // The call, or the status it answers bound to a temporary (a refusal throws).
            let call = b.stmts.iter().find_map(|s| match &s.kind {
                S::Expr(c) | S::Let { init: Some(c), .. } => match &c.kind {
                    E::Call {
                        callee: Callee::Def(f, _),
                        args,
                    } if Some(*f) == added_define => Some(args),
                    _ => None,
                },
                _ => None,
            });
            if let (Some(args), Some(S::Let { init: Some(x), .. })) =
                (call, b.stmts.first().map(|s| &s.kind))
            {
                let value = args.get(2).map(|v| unwrap_to_dyn(v).ty);
                u.defines.push((unwrap_to_dyn(x).ty, value, e.span));
            }
        }
        E::New {
            def: g,
            type_args: targs,
            ..
        }
        | E::AdtLit {
            def: g,
            type_args: targs,
            ..
        } if !targs.is_empty() => {
            u.sites.push((*g, targs.clone(), e.span));
            if let Some(c) = ctors.get(g) {
                u.sites.push((*c, targs.clone(), e.span));
            }
            made.push((at, *g, targs.clone(), e.span));
        }
        E::Call {
            callee: Callee::Def(g, targs),
            ..
        }
        | E::FnRef(g, targs)
            if !targs.is_empty() =>
        {
            u.sites.push((*g, targs.clone(), e.span))
        }
        _ => {}
    };
    let mut out = vec![];
    let mut seen = FxHashSet::default();
    // Read in place (a finished unit's, in a check by units, is never written).
    let walked = crate::body::lazy_std::walked(cx, cx.info.len().max(cx.defs.len()));
    for &i in walked.iter().filter(|&&i| i < cx.defs.len()) {
        let mut u = Unit::default();
        let at = out.len();
        match &cx.defs[i] {
            Some(Def::Fn(f)) => visit::exprs(&f.body.block, &mut |e| scan(at, &mut u, e)),
            Some(Def::Global(g)) => visit::exprs_in(&g.init, &mut |e| scan(at, &mut u, e)),
            _ => continue,
        }
        seen.insert(i);
        out.push((DefId(i as u32), u));
    }
    for &i in walked.iter().filter(|&&i| i < cx.info.len()) {
        let info = &cx.info[i];
        let at = out.len();
        // A module constant (or a static field) whose initializer is not moved to `defs` yet.
        if let DefInfo::Global(g) = info {
            if let (Some(init), false) = (g.init.as_ref(), seen.contains(&i)) {
                let mut u = Unit::default();
                visit::exprs_in(init, &mut |e| scan(at, &mut u, e));
                out.push((DefId(i as u32), u));
            }
            continue;
        }
        let DefInfo::Adt(a) = info else { continue };
        let mut u = Unit::default();
        let start = a.own_fields_start;
        let own = a.fields[start..].iter().filter_map(|x| x.default.as_ref());
        let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
        for e in own.chain(redefined) {
            visit::exprs_in(e, &mut |e| scan(at, &mut u, e));
        }
        out.push((DefId(i as u32), u));
    }
    // The names of the methods called through a vtable, an interface table or a bound: what an
    // instance's methods may be called as later.
    let mut dispatched: FxHashSet<String> = FxHashSet::default();
    for (_, iface, slot, ..) in &iface_calls {
        if let Some(m) = cx.iface(*iface).and_then(|i| i.methods.get(*slot as usize)) {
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
    for (at, iface, slot, iargs, margs, span) in iface_calls {
        let sites = iface_sites(cx, iface, slot, &iargs, &margs);
        let u = &mut out[at].1;
        u.sites
            .extend(sites.into_iter().map(|(m, targs)| (m, targs, span)));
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
    let mut impls: Vec<_> = (cx.impls.iter())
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
    // An object made as an interface that converts to this one (`o as Ready`, then called as its
    // base): its implementation of that one, of no type parameters.
    let name = cx.iface(iface).and_then(|i| i.methods.get(slot as usize));
    if let Some(name) = name.map(|m| m.name.clone()) {
        for have in cx.converting_to(iface) {
            let at = (cx.iface(have)).and_then(|i| i.methods.iter().position(|m| m.name == name));
            let Some(at) = at else { continue };
            impls.extend(
                (cx.impls.iter())
                    .filter(|i| i.iface == have && i.generics == 0)
                    .map(|i| (i.methods.get(at).copied(), 0, vec![], i.ty)),
            );
        }
    }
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
