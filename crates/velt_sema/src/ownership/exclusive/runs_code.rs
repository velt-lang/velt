//! The functions that may run code of the program not known where they are called: a
//! conversion or loose comparison of a value that may be an object (its `toString` or
//! `valueOf`), any operation on an `any` or `unknown`, a call whose callee is not known (a
//! function value, a method of a type parameter or an interface), an `await`, or a call of a
//! function that may. A generic function given an object as a type parameter can change it only
//! through such code (`let_borrow.rs`); one that runs none changes what it is given only where
//! it takes it `BorrowMut`.

use rustc_hash::{FxHashMap, FxHashSet};

use super::stores::{primitive, runs_methods, Stores};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, PassMode, TyId, TyKind};
use crate::visit_ref::{self, Visit};

/// May converting a value of type `t` (to text, to a number, to JSON, for `console.log`) run a
/// method of the program on it: a class, one of its base classes or one of its subclasses with
/// such a hook ([`hooked_classes`]), or a type that may hold any value (a type parameter, `any`,
/// an interface, a union)? An array or tuple converts its elements, which are below it.
pub(super) fn converts_with_hooks(cx: &Ctx, t: TyId) -> bool {
    if primitive(cx, t) {
        return false;
    }
    match cx.ty.kind(t) {
        TyKind::Array(_) | TyKind::Tuple(_) => false,
        TyKind::Option(inner, _) => converts_with_hooks(cx, *inner),
        // A class or struct; an enum may be a union of classes.
        TyKind::Adt(d, _) if cx.adt(*d).is_some() => cx.hooked_classes.contains(d),
        _ => true,
    }
}

/// The classes and structs whose conversion to text, a number or JSON may run a hook of the
/// program (`toString`, `valueOf`, `[Symbol.toPrimitive]`, `toJSON`, the inspect hook): one
/// declares it, or a base class or a subclass of it does (the object may be of any subclass).
/// Kept in `Ctx::hooked_classes`, for [`converts_with_hooks`].
pub(super) fn hooked_classes(cx: &Ctx) -> FxHashSet<DefId> {
    classes_with(cx, |_| true)
}

/// The classes and structs whose objects code of the program not known where it runs may write:
/// those of [`hooked_classes`] with a hook whose `this` mutation inference made `BorrowMut` (a
/// `toString` that assigns `this.c`, or `this.other.n`), declared by the class, a base or a
/// subclass (#4475); those of the params a function value writes ([`fn_value_writes`], #4580);
/// and every class or struct whose objects such code may reach below those: through fields,
/// elements, payloads, type arguments and the types implementing an interface, any class of a
/// reached class's hierarchy, and every class past a type operator sema left open. A class
/// reached by name alone (a writer, a subclass) stands for each of its instances in the
/// program, whose type arguments the walk takes too (`W<C>`'s `C`). A function that may run such
/// code may change a param of such a type that sema infers unchanged, so lowering marks it
/// neither read-only nor frozen (`hir::Program::code_written`, velt_vir `param_attrs.rs`).
/// Empty in a program without such code.
pub(crate) fn code_written(cx: &Ctx) -> FxHashSet<DefId> {
    code_written_by(cx, |_| true)
}

/// [`code_written`] of the hooks and function values that write and `keep` says (`keep` is asked of
/// each of those).
pub(super) fn code_written_by(cx: &Ctx, keep: impl Fn(DefId) -> bool) -> FxHashSet<DefId> {
    let writes_this = |m: DefId| {
        (cx.fn_info(m).this.as_ref()).is_some_and(|t| t.mode == PassMode::BorrowMut) && keep(m)
    };
    let writers = classes_with(cx, writes_this);
    let (seeds, bound_ifaces) = fn_value_writes(cx, writes_this, &keep);
    if writers.is_empty() && seeds.is_empty() && bound_ifaces.is_empty() {
        return writers;
    }
    // The classes right below each class, and each class's instances. The classes of the modules
    // the program has, as `classes_with` reads them.
    let mut below: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let classes: Vec<DefId> = (crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT))
        .into_iter()
        .map(|i| DefId(i as u32))
        .filter(|d| cx.adt(*d).is_some())
        .collect();
    for &d in &classes {
        if let Some((b, _)) = (cx.adt(d).and_then(|a| a.base)).and_then(|b| cx.class_of(b)) {
            below.entry(b).or_default().push(d);
        }
    }
    let mut instances: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    for t in (0..cx.ty.table.len() as u32).map(TyId) {
        if let TyKind::Adt(d, _) = cx.ty.kind(t) {
            instances.entry(*d).or_default().push(t);
        }
    }
    // The writers, and what function values write (#4580): a generic function's instance
    // writes its type arguments. A type parameter stands for the arguments of the instance it
    // is reached in, which the walk takes on their own, or, where that instance is not known,
    // for its bound (`param_bounds`); and whatever a function value held in a field writes
    // counts on its own: neither stands for every class.
    let mut out = FxHashSet::default();
    let mut named: Vec<DefId> = writers.into_iter().collect();
    let mut named_seen: FxHashSet<DefId> = FxHashSet::default();
    let mut work: Vec<TyId> = seeds
        .into_iter()
        .flat_map(|(t, args)| args.into_iter().chain([t]))
        .collect();
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut all = false;
    // An interface: the types that implement it, as `local_async` reach.rs `held_types` walks
    // them. Not those of one every type implements (`any`, `unknown`: its type is a type
    // parameter): a class converted to one is shared, whose params have no attributes. A generic
    // class implementing it stands for each of its instances.
    let implementors = |iface: DefId, work: &mut Vec<TyId>, named: &mut Vec<DefId>| {
        for i in cx.impls.iter().filter(|i| i.iface == iface) {
            match cx.ty.kind(i.ty) {
                TyKind::Adt(c, _) if i.generics > 0 => named.push(*c),
                _ => work.push(i.ty),
            }
        }
    };
    for (iface, args) in bound_ifaces {
        work.extend(args);
        implementors(iface, &mut work, &mut named);
    }
    loop {
        // A class reached by name alone (a writer, a subclass of a reached class): each of its
        // instances in the program (`W<C>`, whose `C` its hook may write through `v: T`).
        while let Some(d) = named.pop() {
            if named_seen.insert(d) {
                out.insert(d);
                match instances.get(&d) {
                    Some(ts) => work.extend(ts),
                    None => {
                        let fields = cx.adt(d).into_iter().flat_map(|a| a.fields.iter());
                        work.extend(fields.map(|f| f.ty));
                    }
                }
            }
        }
        let Some(t) = work.pop() else { break };
        if all || !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t) {
            TyKind::Adt(d, args) => {
                work.extend(args.iter().copied());
                if let Some(e) = cx.enum_info(*d) {
                    work.extend(e.variants.iter().flat_map(|v| v.payload.iter()).copied());
                } else if let Some(a) = cx.adt(*d) {
                    // Its fields and its base; and every class of its hierarchy: an object
                    // typed as one may be of any class below it, and a param typed as one above
                    // it may point to it.
                    out.insert(*d);
                    named.extend(below.get(d).into_iter().flatten().copied());
                    work.extend(a.fields.iter().map(|f| f.ty).chain(a.base));
                }
            }
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                work.push(*e);
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                work.extend([*a, *b]);
            }
            TyKind::Tuple(ts) => work.extend(ts.iter().copied()),
            TyKind::Dyn(iface, args) => {
                work.extend(args.iter().copied());
                implementors(*iface, &mut work, &mut named);
            }
            TyKind::Op(..) => all = true,
            _ => {}
        }
    }
    if all {
        out.extend(classes);
    }
    out
}

/// The types of the params and captures that the program's function values (closures, named
/// functions and methods used as values) write: a call through a function value does not raise
/// its caller's modes, so a param handed to one stays `Borrow` while the callee writes it
/// (`LocalDef::mutable`, or a method's `this` inferred `BorrowMut`; #4580).
/// Each with the type arguments of its instance, which it may write: a named function used as a
/// value counts once per instance (`bumpT` as a `(x: C) => number` writes a `C`).
/// Where the instance is not known, a type parameter a written type mentions stands for its
/// bound ([`param_bounds`]): returned apart, the interfaces bounding one with their arguments.
/// Only those `keep` says.
fn fn_value_writes(
    cx: &Ctx,
    writes_this: impl Fn(DefId) -> bool,
    keep: impl Fn(DefId) -> bool,
) -> FnValueWrites {
    let mut named: FxHashMap<DefId, Vec<Vec<TyId>>> = FxHashMap::default();
    for (d, args, _) in &cx.fn_values {
        named.entry(*d).or_default().push(args.clone());
    }
    let mut out = vec![];
    let mut ifaces = vec![];
    // By units, of std's unit the functions made values and its closures, as its summary lists
    // them (reading every definition decodes it).
    let all: Vec<usize> = match cx.units_stage {
        crate::units::Stage::App => {
            let base = cx.unit_base;
            let mut v: Vec<usize> = (named.keys().chain(&cx.unit_sums.closures))
                .filter(|d| d.0 < base && crate::body::lazy_std::exists(cx, **d))
                .map(|d| d.0 as usize)
                .chain(base as usize..cx.defs.len())
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        }
        _ => (0..cx.defs.len()).collect(),
    };
    for i in all {
        let d = DefId(i as u32);
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let instances = match named.get(&d) {
            Some(args) => args.clone(),
            None if cx.fn_info(d).kind == FnKind::Closure => vec![vec![]],
            None => continue,
        };
        // Written: marked `mutable` when its function was demoted for being a value, or still
        // `BorrowMut` (a generic function's value goes through a wrapper, which keeps it).
        let locals = &f.body.locals;
        let modes = &cx.fn_info(d).params;
        let first = f.params.len().saturating_sub(modes.len());
        let written: Vec<TyId> = (f.params.iter().enumerate())
            .filter(|(k, p)| {
                locals.get(p.local.0 as usize).is_some_and(|l| l.mutable)
                    || (k.checked_sub(first).and_then(|k| modes.get(k)))
                        .is_some_and(|m| m.mode == PassMode::BorrowMut)
            })
            .map(|(_, p)| p.ty)
            .chain(f.self_ty.filter(|_| writes_this(d)))
            .collect();
        if written.is_empty() || !keep(d) {
            continue;
        }
        for args in instances {
            param_bounds(cx, d, &written, &args, &mut out, &mut ifaces);
            out.extend(written.iter().map(|&t| (t, args.clone())));
        }
    }
    (out, ifaces)
}

/// The types function values write, each with its instance's type arguments, and the interfaces
/// bounding a type parameter they write, with the bound's arguments ([`fn_value_writes`]).
type FnValueWrites = (Vec<(TyId, Vec<TyId>)>, Vec<(DefId, Vec<TyId>)>);

/// The bounds of the type parameters of function `d` that its `written` types mention, where
/// instance `args` does not give the parameter a type of its own: a closure, whose type
/// parameters are its enclosing function's or class's (`args` empty), or a generic function used
/// as a value inside another generic (`bumpT` as a `(x: U) => number`, its argument the other's
/// `U`). Any type given for the parameter is one of its bound's: `U extends Inc` stands for the
/// types implementing `Inc` (pushed to `ifaces`), `U extends C` for `C` and its hierarchy (pushed
/// to `out`). An unbounded parameter stands for nothing: such a value can only be written through
/// a hook, which counts on its own.
fn param_bounds(
    cx: &Ctx,
    d: DefId,
    written: &[TyId],
    args: &[TyId],
    out: &mut Vec<(TyId, Vec<TyId>)>,
    ifaces: &mut Vec<(DefId, Vec<TyId>)>,
) {
    let mut params = vec![];
    for &t in written {
        crate::types::collect_params(&cx.ty, t, &mut params);
    }
    let g = &cx.fn_info(d).generics;
    for p in params {
        let open = args.get(p as usize).is_none_or(|&a| {
            let mut inner = vec![];
            crate::types::collect_params(&cx.ty, a, &mut inner);
            !inner.is_empty()
        });
        if !open {
            continue;
        }
        for b in g.bounds.get(p as usize).into_iter().flatten() {
            ifaces.push((b.iface, b.args.clone()));
        }
        if let Some(c) = g.constraints.get(p as usize).copied().flatten() {
            out.push((c, vec![]));
        }
    }
}

/// The classes and structs that declare a hook method `m` for which `counts(m)` holds, or have
/// a base class or a subclass that does.
fn classes_with(cx: &Ctx, counts: impl Fn(DefId) -> bool) -> FxHashSet<DefId> {
    let hooks = |d: DefId| {
        cx.adt(d).is_some_and(|a| {
            (crate::hooks::NAMES.iter())
                .chain(&["valueOf", "[Symbol.toPrimitive]"])
                .filter_map(|m| a.methods.get(*m))
                .any(|m| counts(m.def))
        })
    };
    let base_of = |d: DefId| {
        (cx.adt(d).and_then(|a| a.base))
            .and_then(|b| cx.class_of(b))
            .map(|(b, _)| b)
    };
    let mut out = FxHashSet::default();
    // The classes of the modules the program has (`lazy_std::defs_of`: by units, std's unit holds
    // every module, and reading a definition decodes it).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        if cx.adt(d).is_none() {
            continue;
        }
        // `d` or a class above it declares a hook (bounded like `Ctx::class_extends`).
        let mut cur = Some(d);
        for _ in 0..64 {
            let Some(c) = cur else { break };
            if hooks(c) {
                out.insert(d);
                break;
            }
            cur = base_of(c);
        }
        // `d` declares one: so may an object typed as any class above it.
        if hooks(d) {
            let mut cur = base_of(d);
            for _ in 0..64 {
                let Some(c) = cur else { break };
                out.insert(c);
                cur = base_of(c);
            }
        }
    }
    out
}

/// Every function that may run code not known where it is called.
pub(super) fn runs_code(cx: &Ctx, stores: &Stores) -> FxHashSet<DefId> {
    struct Scan<'a, 'm> {
        cx: &'a Ctx<'m>,
        stores: &'a Stores,
        runs: bool,
        callees: Vec<DefId>,
    }
    impl Visit for Scan<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            if self.runs {
                return;
            }
            match &e.kind {
                E::Await(_) => self.runs = true,
                // A closure or function made a value here may be called by what it is given to.
                E::Closure(d) | E::FnRef(d, _) => self.callees.push(*d),
                E::New { def, .. } => {
                    self.callees.extend(self.cx.adt(*def).and_then(|a| a.ctor));
                }
                E::Call {
                    callee: Callee::Intrinsic(i),
                    args,
                } => self.runs = args.iter().any(|a| runs_methods(self.cx, *i, a)),
                E::Call { callee, args } => match self.stores.callees(self.cx, callee, args) {
                    Some(cs) => self.callees.extend(cs),
                    None => self.runs = true,
                },
                _ => {}
            }
        }
    }
    let mut runs: FxHashSet<DefId> = FxHashSet::default();
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        // In a check by units, std's code the program has (`lazy_std::walks`, made ready by
        // `param_stores`); a function of std's past it may run anything, as one not known
        // (`Stores::runs_code_fn`).
        if !crate::body::lazy_std::walks(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let mut s = Scan {
            cx,
            stores,
            runs: false,
            callees: vec![],
        };
        visit_ref::block(&f.body.block, &mut s);
        let unknown = |c: &DefId| !crate::body::lazy_std::walks(cx, *c);
        match s.runs || s.callees.iter().any(unknown) {
            true => {
                runs.insert(d);
            }
            false => {
                for c in s.callees {
                    callers.entry(c).or_default().push(d);
                }
            }
        }
    }
    // A function calling one that may run such code may too.
    let mut work: Vec<DefId> = runs.iter().copied().collect();
    while let Some(d) = work.pop() {
        for u in callers.get(&d).into_iter().flatten() {
            if runs.insert(*u) {
                work.push(*u);
            }
        }
    }
    runs
}
