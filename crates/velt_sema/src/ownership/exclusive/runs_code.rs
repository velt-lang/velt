//! The functions that may run code of the program not known where they are called: a
//! conversion or loose comparison of a value that may be an object (its `toString` or
//! `valueOf`), any operation on an `any` or `unknown`, a call whose callee is not known (a
//! function value, a method of a type parameter or an interface), an `await`, or a call of a
//! function that may. A generic function given an object as a type parameter can change it only
//! through such code (`let_borrow.rs`); one that runs none changes what it is given only where
//! it takes it `BorrowMut`.

use rustc_hash::{FxHashMap, FxHashSet};

use super::stores::{primitive, Runs, Stores};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId, FnDef, PassMode, TyId, TyKind};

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
        // In the check of a unit the classes a program derives from the unit's are not known: one of
        // them may have a hook.
        TyKind::Adt(d, _) if cx.adt(*d).is_some() => {
            let derived = || {
                cx.adt(*d)
                    .is_some_and(|a| a.kind == crate::hir::AdtKind::Class)
            };
            cx.hooked_classes.contains(d) || cx.makes_unit() && derived()
        }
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
///
/// Also what a known function writes of a param it only borrows ([`borrowed_writes`]): its caller
/// may hold the same object in another param, which no mode shows (`f(b, b)` of a
/// `(b, c) => { bump(c); … b.count … }`), so for lowering it is code not known (#5375).
///
/// By units, of std's code only what the program has: some function of std's writes an array, so with
/// all of std every call of a function read from an array would hold it (`this.listeners[i](e)`).
/// The code of std's prebuilt objects isn't asked: it takes numbers, texts and addresses only
/// (`crate::entries`), no object of the program's.
pub(crate) fn code_written(cx: &Ctx) -> CodeWritten {
    let has = |d: DefId| crate::body::lazy_std::walks(cx, d);
    let (types, ifaces) = all_borrowed_writes(cx, has);
    written_from(cx, has, types, ifaces)
}

/// The part of [`code_written`] that no mode shows: what functions change while they only borrow
/// it. Not what a hook changes of its own object, which `overlap::Replaced` knows field by field.
///
/// In the check of a unit, before a program's functions are known, everything.
pub(super) fn borrowed_code_written(cx: &Ctx) -> CodeWritten {
    if cx.makes_unit() {
        return CodeWritten {
            any: true,
            ..CodeWritten::default()
        };
    }
    let (types, ifaces) = all_borrowed_writes(cx, |_| true);
    written_from(cx, |_| false, types, ifaces)
}

/// The types of the [`borrowed_writes`] of every function `keep` says, and the interfaces bounding one.
fn all_borrowed_writes(cx: &Ctx, keep: impl Fn(DefId) -> bool) -> FnValueWrites {
    let (mut types, mut ifaces) = (vec![], vec![]);
    for &d in cx.reaches_writes.iter().filter(|d| keep(**d)) {
        let written = borrowed_writes(cx, d);
        if !written.is_empty() {
            param_bounds(cx, d, &written, &[], &mut types, &mut ifaces);
            types.extend(written.into_iter().map(|t| (t, vec![])));
        }
    }
    (types, ifaces)
}

/// What code not known where it runs may write ([`code_written`]).
#[derive(Default, PartialEq)]
pub(crate) struct CodeWritten {
    /// The classes and structs.
    pub classes: FxHashSet<DefId>,
    /// An array or tuple, which has no definition to name it by.
    pub values: bool,
    /// The element types of the arrays, those of one kind of value ([`primitive`]).
    elems: FxHashSet<TyId>,
    /// An array of anything else, or one whose element type is not known.
    objects: bool,
    /// Any array or object (through an `any`, whose type names none).
    any: bool,
}

impl CodeWritten {
    /// May such code write a value of type `t` itself (its own fields, elements or length)?
    pub fn may_write(&self, cx: &Ctx, t: TyId) -> bool {
        match cx.ty.kind(t) {
            TyKind::Array(e) if elem_kind(cx, *e) => self.any || self.elems.contains(e),
            TyKind::Array(_) => self.any || self.objects,
            TyKind::Tuple(_) => self.any || self.values,
            TyKind::Adt(d, _) => self.any || self.classes.contains(d),
            TyKind::Option(x, _) | TyKind::Shared(x) => self.may_write(cx, *x),
            TyKind::Dyn(..) | TyKind::Param(_) | TyKind::Op(..) => {
                self.any || self.values || !self.classes.is_empty()
            }
            _ => false,
        }
    }
}

/// Is an array of `e` told apart from others by `e`: a number, `bool` or string type?
fn elem_kind(cx: &Ctx, e: TyId) -> bool {
    matches!(
        cx.ty.kind(e),
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
    )
}

/// What function `d` and those it may run write while they only borrow it; `None` when it may
/// run code not known where it is called, which may write all of [`borrowed_code_written`].
pub(super) fn written_by(cx: &Ctx, stores: &Stores, d: DefId) -> Option<CodeWritten> {
    let (mut types, mut ifaces) = (vec![], vec![]);
    let mut seen: FxHashSet<DefId> = FxHashSet::from_iter([d]);
    let mut work = vec![d];
    while let Some(d) = work.pop() {
        // A function being checked is taken out: what it writes is not read here.
        let (r, true) = (stores.runs.get(&d)?, cx.defs[d.0 as usize].is_some()) else {
            return None;
        };
        if r.runs {
            return None;
        }
        let written = borrowed_writes(cx, d);
        param_bounds(cx, d, &written, &[], &mut types, &mut ifaces);
        types.extend(written.into_iter().map(|t| (t, vec![])));
        work.extend(r.callees.iter().copied().filter(|c| seen.insert(*c)));
    }
    Some(written_from(cx, |_| false, types, ifaces))
}

/// The types of the params and captures that function `d` changes while it only borrows them: a
/// closure's, a function value's, and one written with no mode that says so (through an upcast,
/// a local that is the same object, one of its parts). Not one it only gives, as it is, to a
/// function value: what those write counts on its own ([`fn_value_writes`]), and a value that only
/// reads its param leaves it read-only.
fn borrowed_writes(cx: &Ctx, d: DefId) -> Vec<TyId> {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return vec![];
    };
    let info = cx.fn_info(d);
    let captures = f.captures.len();
    let changed = |i: usize| {
        let (bits, k) = match i.checked_sub(captures) {
            Some(k) => (info.written_params, k),
            None => (info.written_captures, i),
        };
        // One past the bits may be.
        k >= 64 || bits & (1 << k) != 0
    };
    (f.params.iter().enumerate())
        .filter(|(_, p)| p.mode == PassMode::Borrow)
        .filter(|(i, _)| changed(*i))
        .map(|(_, p)| p.ty)
        .collect()
}

/// [`code_written`] of the hooks and function values that write and `keep` says (`keep` is asked of
/// each of those).
pub(super) fn code_written_by(cx: &Ctx, keep: impl Fn(DefId) -> bool) -> FxHashSet<DefId> {
    written_from(cx, keep, vec![], vec![]).classes
}

/// [`code_written_by`], and what else is written: `types` and the types implementing `ifaces`.
fn written_from(
    cx: &Ctx,
    keep: impl Fn(DefId) -> bool,
    types: Vec<(TyId, Vec<TyId>)>,
    ifaces: Vec<(DefId, Vec<TyId>)>,
) -> CodeWritten {
    let writes_this = |m: DefId| {
        (cx.fn_info(m).this.as_ref()).is_some_and(|t| t.mode == PassMode::BorrowMut) && keep(m)
    };
    let writers = classes_with(cx, writes_this);
    let (mut seeds, mut bound_ifaces) = fn_value_writes(cx, writes_this, &keep);
    seeds.extend(types);
    bound_ifaces.extend(ifaces);
    if writers.is_empty() && seeds.is_empty() && bound_ifaces.is_empty() {
        return CodeWritten::default();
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
    let (mut all, mut values) = (false, false);
    let (mut elems, mut objects, mut any) = (FxHashSet::default(), false, false);
    // An interface: the types that implement it, as `local_async` reach.rs `held_types` walks
    // them. Not those of one every type implements (`any`, `unknown`: its type is a type
    // parameter): a class converted to one is shared, whose params have no attributes. A generic
    // class implementing it stands for each of its instances.
    let implementors = |iface: DefId, work: &mut Vec<TyId>, named: &mut Vec<DefId>| {
        for i in (cx.impls.iter()).filter(|i| i.iface == iface && cx.has_impl(i)) {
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
            TyKind::Array(e) => {
                values = true;
                match elem_kind(cx, *e) {
                    true => {
                        elems.insert(*e);
                    }
                    false => objects = true,
                }
            }
            TyKind::Tuple(_) => values = true,
            TyKind::Dyn(..) => any = true,
            _ => {}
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
    CodeWritten {
        classes: out,
        values: values || all,
        elems,
        objects,
        any: any || all,
    }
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
        let mut written = params_written(cx, d, f);
        written.extend(f.self_ty.filter(|_| writes_this(d)));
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

/// The types of the params the function value `d` writes: marked `mutable` when its function was
/// demoted for being a value, or still `BorrowMut` (a generic function's value goes through a
/// wrapper, which keeps it).
pub(super) fn params_written(cx: &Ctx, d: DefId, f: &FnDef) -> Vec<TyId> {
    let locals = &f.body.locals;
    let modes = &cx.fn_info(d).params;
    let first = f.params.len().saturating_sub(modes.len());
    (f.params.iter().enumerate())
        .filter(|(k, p)| {
            locals.get(p.local.0 as usize).is_some_and(|l| l.mutable)
                || (k.checked_sub(first).and_then(|k| modes.get(k)))
                    .is_some_and(|m| m.mode == PassMode::BorrowMut)
        })
        .map(|(_, p)| p.ty)
        .collect()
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

/// The names of the methods a conversion of an object may run.
pub(super) fn hook_names() -> impl Iterator<Item = &'static str> {
    (crate::hooks::NAMES.iter())
        .chain(&["valueOf", "[Symbol.toPrimitive]"])
        .copied()
}

/// The classes and structs that declare a hook method `m` for which `counts(m)` holds, or have
/// a base class or a subclass that does.
fn classes_with(cx: &Ctx, counts: impl Fn(DefId) -> bool) -> FxHashSet<DefId> {
    let hooks = |d: DefId| {
        cx.adt(d).is_some_and(|a| {
            hook_names()
                .filter_map(|m| a.methods.get(m))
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

/// The bodies of each generated function, one per instance (`crate::generated`).
pub(super) fn generated_bodies(cx: &Ctx) -> FxHashMap<DefId, Vec<DefId>> {
    let mut out: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for ((g, _), body) in &cx.gen.binding.bound {
        out.entry(*g).or_default().push(*body);
    }
    out
}

/// Adds to `Ctx::runs_code` every function that may run code not known where it is called, from what
/// each walked body says ([`super::stores::Runs`], found by `param_stores`' walk of the same bodies);
/// and to `Ctx::reaches_writes`, for lowering, every one that may run that or a function that changes
/// what it only borrows ([`borrowed_writes`]). What the two hold of functions that are not among
/// `found` stands: they call none of those.
pub(super) fn runs_code(cx: &mut Ctx, found: &[(DefId, Runs)], generated: &[(DefId, &Vec<DefId>)]) {
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let (mut run, mut reach): (Vec<DefId>, Vec<DefId>) = (vec![], vec![]);
    // In a check by units, a function of std's past `lazy_std::walks` may run anything, as one
    // not known (`Stores::runs_code_fn`).
    let runs = |c: &DefId| cx.runs_code.contains(c) || !crate::body::lazy_std::walks(cx, *c);
    for (d, r) in found {
        let reaches = |c: &DefId| cx.reaches_writes.contains(c);
        if r.callees.iter().any(reaches) || !borrowed_writes(cx, *d).is_empty() {
            reach.push(*d);
        }
        match r.runs || r.callees.iter().any(runs) {
            true => run.push(*d),
            false => {
                for &c in &r.callees {
                    callers.entry(c).or_default().push(*d);
                }
            }
        }
    }
    // A function calling one that may run such code may too.
    let spread = |callers: &FxHashMap<DefId, Vec<DefId>>,
                  set: &mut FxHashSet<DefId>,
                  mut work: Vec<DefId>| {
        let mut added = work.clone();
        set.extend(work.iter().copied());
        while let Some(d) = work.pop() {
            for u in callers.get(&d).into_iter().flatten() {
                if set.insert(*u) {
                    work.push(*u);
                    added.push(*u);
                }
            }
        }
        added
    };
    reach.extend(spread(&callers, &mut cx.runs_code, run));
    // A generated function (`JSON.stringify`'s writer) runs the body generated for each of its
    // instances, which calls a `toJSON` of the program (#5472). For lowering only: the checks see
    // such a call as they did.
    for (g, bodies) in generated {
        if bodies.iter().any(|b| cx.reaches_writes.contains(b)) {
            reach.push(*g);
        }
        for b in *bodies {
            callers.entry(*b).or_default().push(*g);
        }
    }
    spread(&callers, &mut cx.reaches_writes, reach);
}

/// What function `d` adds to [`borrowed_code_written`], where it does.
pub(super) fn adds_written(cx: &Ctx, d: DefId) -> Option<Added> {
    let written = borrowed_writes(cx, d);
    if written.is_empty() || !cx.reaches_writes.contains(&d) {
        return None;
    }
    let (mut types, mut ifaces) = (vec![], vec![]);
    param_bounds(cx, d, &written, &[], &mut types, &mut ifaces);
    types.extend(written.into_iter().map(|t| (t, vec![])));
    Some((types, ifaces))
}

/// The types that a function writes, with their arguments, and the interfaces bounding them.
pub(super) type Added = FnValueWrites;
