//! The instantiation sites of a body besides a direct generic call (`Callee::Def`), for the passes
//! that carry a generic definition's requirements to its concrete instances
//! (`record_keys::check_instantiations`, `type_level::instances`):
//!
//! - a function used as a value (`FnRef`, also a static method), which lowering instantiates
//!   with the reference's type arguments like a call;
//! - `new C<A>(…)` and a literal of `C<A>`: the constructor runs with the arguments of the class
//!   that declares it, and the field initializers of `C` and of each base class with theirs
//!   (the initializers of a class are a unit of their own, keyed by the class: [`for_each_init`]);
//! - a method call through a type parameter with type arguments of its own
//!   (`s.area<string>(…)`, `s: S`, `S extends Sh`): which method runs is only known once `S`
//!   is ([`ParamCall`]).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::dispatch::{class_chain, Rounds};
use crate::hir::{AdtKind, Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::types::collect_params;
use crate::types::Types;
use crate::units::kind;

/// The types one function body (or one type's field initializers) mentions, and the
/// definitions it instantiates.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Uses {
    /// Every type mentioned (expressions, locals, type arguments), with its first span.
    pub types: Vec<(TyId, Span)>,
    pub calls: Vec<(DefId, Vec<TyId>, Span)>,
    /// The guard bits of each of `calls` ([`carry_guard`]).
    pub guards: Vec<u64>,
    pub closures: Vec<DefId>,
    /// The guard bits of each of `closures`, where the closure is made.
    pub closure_guards: Vec<u64>,
    /// The conversions to an interface value or a dynamic type: `ToDyn` of any value, and an
    /// `Upcast` whose operand is already an interface value (to `any` or a wider interface; a
    /// `ToDyn` made that interface value). The type converted, the type it converts to, and
    /// the span.
    pub converts: Vec<(TyId, TyId, Span)>,
    /// The methods the class types among `types` dispatch dynamically to, with those types'
    /// arguments and the span of the type (filled by the pass: `dispatch::Dispatch`).
    pub dyn_calls: Vec<(DefId, Vec<TyId>, Span)>,
    pub param_calls: Vec<(ParamCall, Span)>,
}

impl Uses {
    /// The defs whose requirements this unit's requirements are made of (those of param calls
    /// are found during the visits: [`resolve_param_calls`]).
    pub(crate) fn reads(&self) -> impl Iterator<Item = DefId> + '_ {
        let calls = self.calls.iter().map(|(d, _, _)| *d);
        let dyn_calls = self.dyn_calls.iter().map(|(d, _, _)| *d);
        calls.chain(self.closures.iter().copied()).chain(dyn_calls)
    }

    /// The work of one visit, for [`crate::dispatch::instantiation_work`].
    pub(crate) fn size(&self) -> u64 {
        let n = self.types.len() + self.calls.len() + self.closures.len();
        (n + self.dyn_calls.len() + self.param_calls.len()) as u64
    }
}

/// The [`Uses`] of every function body (with its parameter and result types if `signature`),
/// in definition order, followed by those of the field initializers of each struct and class (a
/// unit of their own, keyed by the type, which `new` and literals of the type instantiate).
pub(crate) fn collect(cx: &mut Ctx, signature: bool) -> Vec<(DefId, Uses)> {
    collect_with(cx, signature, 0, true, false, None)
}

/// [`collect_from`] of the function bodies and module constants' initializers in `units` alone
/// (without [`Uses::types`]).
pub(crate) fn collect_units(cx: &mut Ctx, units: &FxHashSet<DefId>) -> Vec<(DefId, Uses)> {
    collect_with(cx, false, 0, false, true, Some(units))
}

/// [`collect_from`] of the function bodies, module constants' initializers and field
/// initializers of `units` alone, whenever they were made.
pub(crate) fn collect_of(
    cx: &mut Ctx,
    types: bool,
    units: &FxHashSet<DefId>,
) -> Vec<(DefId, Uses)> {
    collect_with(cx, false, 0, types, true, Some(units))
}

/// [`collect`] of the definitions from `from` on (those made since an earlier collection);
/// without `types`, [`Uses::types`] stays empty (the calls are all a caller needs, when no
/// method can be dispatched to). The initializers of module variables are units too, keyed by
/// the variable (a module constant made by `JSON.parse` instantiates its generated decoder).
pub(crate) fn collect_from(
    cx: &mut Ctx,
    signature: bool,
    from: usize,
    types: bool,
) -> Vec<(DefId, Uses)> {
    collect_with(cx, signature, from, types, true, None)
}

fn collect_with(
    cx: &mut Ctx,
    signature: bool,
    from: usize,
    types: bool,
    globals: bool,
    only: Option<&FxHashSet<DefId>>,
) -> Vec<(DefId, Uses)> {
    // In a check by units, std's code the program has (`lazy_std::walks`): the rest instantiates
    // nothing for the program, as std lazy std doesn't load.
    crate::body::lazy_std::prepare_walk(cx);
    let walks = |d: DefId| crate::body::lazy_std::walks(cx, d);
    let wanted = |d: DefId| only.is_none_or(|u| u.contains(&d)) && walks(d);
    let mut out: Vec<(DefId, Uses, News)> = vec![];
    let converts = converts(cx);
    // The functions std's unit keeps the sites of are not read, which decodes them.
    let bodies = crate::body::lazy_std::walked(cx, cx.defs.len());
    for i in bodies.into_iter().filter(|&i| i >= from) {
        let d = DefId(i as u32);
        if only.is_some_and(|u| !u.contains(&d)) {
            continue;
        }
        let Some(found) = sites_of(cx, &converts, d, types) else {
            continue;
        };
        let mut u = found.uses;
        if !types {
            u.types = found.ops;
        } else if signature {
            let mut all: Vec<(TyId, Span)> = vec![];
            for t in found.signature {
                if !all.iter().any(|(a, _)| *a == t) {
                    all.push((t, found.span));
                }
            }
            u.types.retain(|(t, _)| !all.iter().any(|(a, _)| a == t));
            all.append(&mut u.types);
            u.types = all;
        }
        out.push((d, u, found.news));
    }
    let mut inits: FxHashMap<DefId, (Uses, News, FxHashSet<TyId>)> = FxHashMap::default();
    // Asked before a record is read: reading one of a unit's decodes it.
    let kind = |d: DefId| cx.kind_of(d.0 as usize);
    let keep =
        |d: DefId| d.0 as usize >= from && wanted(d) && matches!(kind(d), kind::ADT | kind::GLOBAL);
    for_each_init_of(&cx.ty, &cx.info, globals, &keep, &mut |tys, d, e| {
        let (u, news, seen) = inits.entry(d).or_default();
        add_site(tys, u, news, seen, e, 0, types);
        convert_site(u, seen, e, &converts);
    });
    // A module constant's initializer: lowering evaluates it where it is read
    // (`hir::GlobalDef::init`), in whichever function reads it, so it is a unit of its own.
    let globals = (from..cx.info.len()).filter(|&i| {
        let d = DefId(i as u32);
        wanted(d) && kind(d) == kind::GLOBAL
    });
    for i in globals {
        let DefInfo::Global(g) = &cx.info[i] else {
            continue;
        };
        let Some(init) = g.init.as_ref() else {
            continue;
        };
        let (u, news, seen) = inits.entry(DefId(i as u32)).or_default();
        crate::visit_ref::exprs_in(init, &mut |e: &Expr| {
            add_site(&cx.ty, u, news, seen, e, 0, types);
            convert_site(u, seen, e, &converts);
        });
    }
    let mut inits: Vec<_> = inits.into_iter().collect();
    inits.sort_by_key(|(d, _)| *d);
    out.extend(inits.into_iter().map(|(d, (u, news, _))| (d, u, news)));
    out.into_iter()
        .map(|(d, mut u, news)| {
            for (c, targs, span, guard) in news {
                for (callee, args) in constructed(cx, c, targs) {
                    u.calls.push((callee, args, span));
                    u.guards.push(guard);
                }
            }
            (d, u)
        })
        .collect()
}

/// The types constructed in a body ([`constructed`]), with the span and guard bits of each.
type News = Vec<(DefId, Vec<TyId>, Span, u64)>;

/// The conversions whose requirement is a type of its own ([`convert_site`]).
type Converts = FxHashMap<(TyId, TyId, Span), TyId>;

/// The sites of one function's body, for every caller of [`collect_with`]. Std's unit keeps those
/// of its functions ([`crate::units::code`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sites {
    /// [`Uses::types`] without the signature's.
    uses: Uses,
    /// The types of the parameters and the result, and where the body is.
    signature: Vec<TyId>,
    span: Span,
    /// The requirements of conversions among the types, all that a caller asking for no types
    /// is given of them.
    ops: Vec<(TyId, Span)>,
    news: News,
}

/// The sites of the functions of `cx`, for std's unit to keep.
pub(crate) fn sites(cx: &Ctx) -> Vec<Option<Sites>> {
    let converts = converts(cx);
    (0..cx.info.len())
        .map(|i| scan(cx, &converts, DefId(i as u32), true))
        .collect()
}

fn converts(cx: &Ctx) -> Converts {
    let mut converts = cx.type_level.converts.clone();
    converts.extend(cx.type_level.inline.reads.iter().map(|(&k, &v)| (k, v)));
    converts
}

/// The sites of function `d`: what std's unit keeps of one of its functions, or what its body has
/// ([`scan`]). `None` for a definition without a body.
fn sites_of(cx: &Ctx, converts: &Converts, d: DefId, types: bool) -> Option<Sites> {
    let Some(kept) = cx.kept_code(d) else {
        return scan(cx, converts, d, types);
    };
    if crate::body::lazy_std::kept_check() {
        assert_eq!(
            kept.sites,
            scan(cx, converts, d, true),
            "ICE: the instantiation sites kept of std's definition {} are not its body's",
            d.0
        );
    }
    kept.sites.clone()
}

/// The sites the body of function `d` has (without [`Uses::types`] unless `types`).
fn scan(cx: &Ctx, converts: &Converts, d: DefId, types: bool) -> Option<Sites> {
    let Some(Def::Fn(f)) = cx.defs.get(d.0 as usize)?.as_ref() else {
        return None;
    };
    let tys = &cx.ty;
    let mut s = Sites {
        span: f.body.block.span,
        ..Sites::default()
    };
    if types {
        s.signature = f.params.iter().map(|p| p.ty).chain([f.ret]).collect();
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut seen_ops: FxHashSet<TyId> = FxHashSet::default();
    let guards = guards_of(tys, &f.body.block);
    for l in f.body.locals.iter().filter(|_| types) {
        if seen.insert(l.ty) {
            s.uses.types.push((l.ty, l.span));
        }
    }
    crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
        let guard = guards.get(&(e as *const Expr)).copied().unwrap_or(0);
        add_site(tys, &mut s.uses, &mut s.news, &mut seen, e, guard, types);
        let Some(op) = convert_op(e, converts) else {
            return;
        };
        if seen_ops.insert(op) {
            s.ops.push((op, e.span));
        }
        if types && seen.insert(op) {
            s.uses.types.push((op, e.span));
        }
    });
    Some(s)
}

/// Records the requirement of conversion `e` ([`convert_op`]) as a type `e` mentions, so each
/// instantiation reduces it.
fn convert_site(u: &mut Uses, seen: &mut FxHashSet<TyId>, e: &Expr, converts: &Converts) {
    if let Some(op) = convert_op(e, converts) {
        if seen.insert(op) {
            u.types.push((op, e.span));
        }
    }
}

/// The requirement (`TyOp::Convert`) of conversion `e` (an `Upcast` between two types whose
/// fields are known only per instantiation, `crate::generic_spread`).
fn convert_op(e: &Expr, converts: &Converts) -> Option<TyId> {
    use crate::hir::{ExprKind as H, Intrinsic};
    if converts.is_empty() {
        return None;
    }
    let key = match &e.kind {
        H::Upcast(inner) => (inner.ty, e.ty, e.span),
        // A value of a generic body boxed as a dynamic type (`never_call_requirement`).
        H::ToDyn { expr, .. } => (expr.ty, e.ty, e.span),
        H::Call {
            callee: crate::hir::Callee::Intrinsic(Intrinsic::KeyRead | Intrinsic::KeyWrite),
            args,
        } => (args[0].ty, args[1].ty, e.span),
        H::Call {
            callee: crate::hir::Callee::Intrinsic(Intrinsic::SpreadObject),
            ..
        } => (e.ty, e.ty, e.span),
        // A member of an intersection's part (`crate::part_access`).
        H::Call {
            callee: Callee::ParamMethod { .. },
            args,
        } => (args.first()?.ty, e.ty, e.span),
        _ => return None,
    };
    converts.get(&key).copied()
}

/// Records what expression `e` mentions and instantiates in `u` (`news`: the types it
/// constructs, resolved by [`constructed`] afterwards; `guard`: its guard bits).
fn add_site(
    tys: &Types,
    u: &mut Uses,
    news: &mut Vec<(DefId, Vec<TyId>, Span, u64)>,
    seen: &mut FxHashSet<TyId>,
    e: &Expr,
    guard: u64,
    types: bool,
) {
    if types && seen.insert(e.ty) {
        u.types.push((e.ty, e.span));
    }
    let mut mention = |u: &mut Uses, ts: &[TyId]| {
        for t in ts.iter().filter(|_| types) {
            if seen.insert(*t) {
                u.types.push((*t, e.span));
            }
        }
    };
    match site(tys, e) {
        Some(Site::Call(d, targs)) => {
            mention(u, &targs);
            u.calls.push((d, targs, e.span));
            u.guards.push(guard);
        }
        Some(Site::Closure(c)) => {
            u.closures.push(c);
            u.closure_guards.push(guard);
        }
        Some(Site::New(d, targs)) => news.push((d, targs, e.span, guard)),
        Some(Site::Param(p)) => {
            mention(u, &p.margs);
            u.param_calls.push((p, e.span));
        }
        None => {}
    }
    match &e.kind {
        E::ToDyn { expr, .. } => u.converts.push((expr.ty, e.ty, e.span)),
        E::Upcast(inner) if matches!(tys.kind(inner.ty), TyKind::Dyn(..)) => {
            u.converts.push((inner.ty, e.ty, e.span))
        }
        _ => {}
    }
}

/// One instantiation site.
enum Site {
    /// A direct call or a function value: the definition and its type arguments.
    Call(DefId, Vec<TyId>),
    Closure(DefId),
    /// `new C<A>(…)` or a literal of `C<A>`: see [`constructed`].
    New(DefId, Vec<TyId>),
    Param(ParamCall),
}

/// The site expression `e` is, if any.
fn site(tys: &Types, e: &Expr) -> Option<Site> {
    Some(match &e.kind {
        E::Call {
            callee: Callee::Def(d, targs),
            ..
        }
        | E::FnRef(d, targs)
            if !targs.is_empty() =>
        {
            Site::Call(*d, targs.clone())
        }
        E::Closure(c) => Site::Closure(*c),
        E::New { def, type_args, .. } | E::AdtLit { def, type_args, .. } => {
            Site::New(*def, type_args.clone())
        }
        E::Call {
            callee:
                Callee::ParamMethod {
                    iface,
                    slot,
                    method_type_args,
                    ..
                },
            args,
        } if !method_type_args.is_empty() => Site::Param(ParamCall {
            recv: args.first()?.ty,
            iface: *iface,
            slot: *slot,
            margs: method_type_args.clone(),
        }),
        // A generic method called on an interface value runs the method of each
        // implementation ([`ParamCall::targets`]).
        E::Call {
            callee:
                Callee::Dyn {
                    slot,
                    method_type_args,
                },
            args,
        } if !method_type_args.is_empty() => {
            let recv = args.first()?.ty;
            let TyKind::Dyn(iface, _) = tys.kind(recv) else {
                return None;
            };
            Site::Param(ParamCall {
                recv,
                iface: *iface,
                slot: *slot,
                margs: method_type_args.clone(),
            })
        }
        _ => return None,
    })
}

/// What constructing `def<targs>` instantiates: its constructor (with the arguments of the
/// class that declares it), and the initializer unit of it and each base class.
pub(crate) fn constructed(cx: &mut Ctx, def: DefId, targs: Vec<TyId>) -> Vec<(DefId, Vec<TyId>)> {
    let Some(ctor) = cx
        .adt(def)
        .filter(|a| a.kind != AdtKind::Anon)
        .map(|a| a.ctor)
    else {
        return vec![];
    };
    let chain = class_chain(cx, def, targs);
    let owner = ctor.and_then(|c| match &cx.info[c.0 as usize] {
        DefInfo::Fn(f) => f.owner,
        _ => None,
    });
    let mut out = vec![];
    for (c, args) in chain {
        if args.is_empty() {
            continue;
        }
        if let Some(ctor) = ctor.filter(|_| Some(c) == owner) {
            out.push((ctor, args.clone()));
        }
        out.push((c, args));
    }
    out
}

/// Visits the field initializers of every struct and class (own fields and the inherited ones
/// it gives an initializer), in terms of its type parameters, with the type's def.
pub(crate) fn for_each_init(
    tys: &Types,
    infos: &crate::ctx::DefTable<DefInfo>,
    globals: bool,
    f: &mut dyn FnMut(&Types, DefId, &Expr),
) {
    for_each_init_of(tys, infos, globals, &|_| true, f);
}

/// [`for_each_init`] of the definitions `keep` holds, asked before each is read (reading one of
/// a unit's decodes it).
pub(crate) fn for_each_init_of(
    tys: &Types,
    infos: &crate::ctx::DefTable<DefInfo>,
    globals: bool,
    keep: &dyn Fn(DefId) -> bool,
    f: &mut dyn FnMut(&Types, DefId, &Expr),
) {
    for i in (0..infos.len()).filter(|&i| keep(DefId(i as u32))) {
        let d = DefId(i as u32);
        let info = &infos[i];
        if let DefInfo::Global(g) = info {
            if let Some(e) = g.init.as_ref().filter(|_| globals) {
                crate::visit_ref::exprs_in(e, &mut |e| f(tys, d, e));
            }
            continue;
        }
        let DefInfo::Adt(a) = info else { continue };
        let start = a.own_fields_start;
        let own = a.fields[start..].iter().filter_map(|x| x.default.as_ref());
        let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
        for e in own.chain(redefined) {
            crate::visit_ref::exprs_in(e, &mut |e| f(tys, d, e));
        }
    }
}

/// A call of a generic interface method through a type parameter with type arguments of its
/// own (`s.area<string>(…)`): the implementing method of the receiver's type runs, with that
/// type's arguments followed by `margs` (as lowering resolves it).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ParamCall {
    pub recv: TyId,
    pub iface: DefId,
    pub slot: u32,
    pub margs: Vec<TyId>,
}

impl ParamCall {
    pub(crate) fn subst(&self, cx: &mut Ctx, args: &[TyId]) -> ParamCall {
        ParamCall {
            recv: cx.subst(self.recv, args),
            iface: self.iface,
            slot: self.slot,
            margs: self.margs.iter().map(|t| cx.subst(*t, args)).collect(),
        }
    }

    /// Instantiated with the arguments a dynamically dispatched method runs with; `None` if it
    /// mentions the method's own type parameters (as `dispatch::instantiate`).
    pub(crate) fn instantiate(&self, cx: &mut Ctx, args: &[TyId]) -> Option<ParamCall> {
        let mut ps = vec![];
        for t in std::iter::once(&self.recv).chain(&self.margs) {
            collect_params(&cx.ty, *t, &mut ps);
        }
        ps.iter()
            .all(|p| (*p as usize) < args.len())
            .then(|| self.subst(cx, args))
    }

    /// Is the receiver's type still a type parameter (or made of one)?
    pub(crate) fn generic(&self, cx: &Ctx) -> bool {
        let mut ps = vec![];
        collect_params(&cx.ty, self.recv, &mut ps);
        !ps.is_empty()
    }

    /// The method that runs for a concrete receiver, with its type arguments.
    pub(crate) fn resolve(&self, cx: &mut Ctx) -> Option<(DefId, Vec<TyId>)> {
        let (index, _, implementor) = cx.find_impl(self.recv, self.iface)?;
        self.method_of(cx, index, implementor)
    }

    /// The methods that may run for a concrete receiver: the one [`Self::resolve`] finds, or for
    /// a generic method called on an interface value (`Callee::Dyn`), the method of every
    /// implementation of the interface, for each type the program has made that it implements
    /// it for (an implementation that is not generic has its one type).
    pub(crate) fn targets(&self, cx: &mut Ctx) -> Vec<(DefId, Vec<TyId>)> {
        let TyKind::Dyn(i, dargs) = cx.ty.kind(self.recv).clone() else {
            return self.resolve(cx).into_iter().collect();
        };
        if i != self.iface {
            return vec![];
        }
        let mut out = vec![];
        for index in 0..cx.impls.len() as u32 {
            let imp = &cx.impls[index as usize];
            if imp.iface != i {
                continue;
            }
            // A generic closure made in a generic function runs at that function's type
            // arguments too, which are not known here.
            if let TyKind::Closure(c) = *cx.ty.kind(imp.ty) {
                let own = match &cx.info[c.0 as usize] {
                    DefInfo::Fn(f) => f.generics.len(),
                    _ => 0,
                };
                if own != self.margs.len() {
                    continue;
                }
            }
            let found = match imp.generics {
                0 => cx.try_impl(index, imp.ty).into_iter().collect(),
                _ => made_instances(cx, index),
            };
            for (_, iargs, implementor) in found {
                if iargs == dargs {
                    out.extend(self.method_of(cx, index, implementor));
                }
            }
            // A generic implementation may also be made only where a generic function is
            // instantiated (`new TG<X[]>` in `mk<X>`), which interns no concrete type here:
            // the method at the call's type arguments, its owner's left unknown (`error`), so
            // what it needs of those alone is still reached.
            let imp = &cx.impls[index as usize];
            let (generics, pattern, iargs) = (imp.generics, imp.ty, imp.iface_args.clone());
            if generics > 0 && iargs == dargs {
                let unknown = vec![cx.ty.error; generics as usize];
                let implementor = cx.subst(pattern, &unknown);
                out.extend(self.method_of(cx, index, implementor));
            }
        }
        out
    }

    /// The method of impl `index` for `implementor` that this call runs, with its type
    /// arguments.
    fn method_of(&self, cx: &mut Ctx, index: u32, implementor: TyId) -> Option<(DefId, Vec<TyId>)> {
        let imp = cx.impls.get(index as usize)?;
        let (pattern, generics, iface_args) = (imp.ty, imp.generics, imp.iface_args.clone());
        let method = *imp.methods.get(self.slot as usize)?;
        let is_default = cx
            .iface(self.iface)
            .and_then(|i| i.methods.get(self.slot as usize))
            .is_some_and(|m| m.default == Some(method));
        let mut binds = vec![None; generics as usize];
        cx.match_ty(pattern, implementor, &mut binds);
        let binds: Vec<TyId> = binds
            .into_iter()
            .map(|b| b.unwrap_or(cx.ty.error))
            .collect();
        let mut args: Vec<TyId> = if is_default {
            let mut a: Vec<TyId> = iface_args.iter().map(|t| cx.subst(*t, &binds)).collect();
            a.push(implementor);
            a
        } else {
            binds
        };
        args.extend(self.margs.iter().copied());
        Some((method, args))
    }
}

/// The concrete types generic impl `index` implements its interface for, among the types
/// interned so far, as `Ctx::try_impl` gives them.
fn made_instances(cx: &mut Ctx, index: u32) -> Vec<(u32, Vec<TyId>, TyId)> {
    let pattern = cx.impls[index as usize].ty;
    let shape = std::mem::discriminant(cx.ty.kind(pattern));
    let mut out = vec![];
    for t in 0..cx.ty.table.len() as u32 {
        let t = TyId(t);
        if std::mem::discriminant(cx.ty.kind(t)) != shape {
            continue;
        }
        let mut ps = vec![];
        collect_params(&cx.ty, t, &mut ps);
        if ps.is_empty() {
            out.extend(cx.try_impl(index, t));
        }
    }
    out
}

/// What a pass takes from each method a param call resolves to (see [`resolve_param_calls`]).
pub(crate) type MethodReqs<'a> = dyn FnMut(&mut Ctx, DefId, &[TyId]) -> Vec<ParamCall> + 'a;

/// Upper bound on the param calls one visit resolves (a method whose param calls grow their
/// own receiver would otherwise never end).
const RESOLVE_LIMIT: usize = 10_000;

/// Resolves the param calls that reach the function at `at` (`Rounds` index): those whose
/// receiver is concrete run a known method, which the function now reads ([`Rounds::read`]);
/// `method` takes each (method, type arguments) and returns the method's own param calls,
/// instantiated. Returns the ones still generic: requirements of the function itself.
pub(crate) fn resolve_param_calls(
    cx: &mut Ctx,
    rounds: &mut Rounds,
    at: usize,
    pending: Vec<ParamCall>,
    method: &mut MethodReqs,
) -> Vec<ParamCall> {
    let mut generic = vec![];
    let mut done: FxHashSet<ParamCall> = FxHashSet::default();
    let mut stack = pending;
    while let Some(p) = stack.pop() {
        if done.len() >= RESOLVE_LIMIT || !done.insert(p.clone()) {
            continue;
        }
        if p.generic(cx) {
            generic.push(p);
            continue;
        }
        for (m, args) in p.targets(cx) {
            rounds.read(at, m);
            stack.extend(method(cx, m, &args));
        }
        // The call may run the method of an instance of a generic implementation found later
        // (`type_level::instances`, which reports it as a change of the class).
        if let TyKind::Dyn(i, _) = cx.ty.kind(p.recv).clone() {
            for imp in cx.impls.iter().filter(|m| m.iface == i && m.generics > 0) {
                if let TyKind::Adt(d, _) = cx.ty.kind(imp.ty) {
                    rounds.read(at, *d);
                }
            }
        }
    }
    generic
}

/// Guard bits (a bit per type parameter whose primitive guard encloses a call or a
/// requirement: `visit_ref::primitive_guards`, issue #1251) of a requirement of `g` with bits
/// `need`, carried to a call `g<targs>` with bits `site` in the caller: `None` when a guarded
/// parameter of `g` is given an object type, so the branch the requirement comes from is not
/// instantiated there; else `site` and the caller's parameter each guarded one is given as is
/// (any other argument may hold a primitive in every instance: that guard is dropped).
pub(crate) fn carry_guard(cx: &Ctx, need: u64, targs: &[TyId], site: u64) -> Option<u64> {
    let mut out = site;
    for (q, t) in targs.iter().enumerate().take(64) {
        if need & (1 << q) == 0 {
            continue;
        }
        if cx.object_only(*t) {
            return None;
        }
        if let crate::hir::TyKind::Param(p) = cx.ty.kind(*t) {
            out |= 1u64.checked_shl(*p).unwrap_or(0);
        }
    }
    Some(out)
}

/// The guard bits of each expression of `b` (`visit_ref::primitive_guards`), keyed by address.
pub(crate) fn guards_of(
    ty: &crate::types::Types,
    b: &crate::hir::Block,
) -> FxHashMap<*const Expr, u64> {
    let param_of = |t: TyId| match ty.kind(t) {
        crate::hir::TyKind::Param(p) => Some(*p),
        _ => None,
    };
    crate::visit_ref::primitive_guards(b, &param_of)
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::sparse::sparse! {
    Uses {
        types, calls, guards, closures, closure_guards, converts, dyn_calls, param_calls,
    }
}
crate::units::codec::structs! {
    Sites { uses, signature, span, ops, news, }
    ParamCall {
        recv, iface, slot, margs,
    }
}
