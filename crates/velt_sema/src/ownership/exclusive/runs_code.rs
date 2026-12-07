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
/// reached class's hierarchy, and every class past a type operator sema left open. A
/// function that may run such code may change a param of such a type that sema infers
/// unchanged, so lowering marks it neither read-only nor frozen (`hir::Program::code_written`,
/// velt_vir `param_attrs.rs`). Empty in a program without such code.
pub(crate) fn code_written(cx: &Ctx) -> FxHashSet<DefId> {
    let writes_this =
        |m: DefId| (cx.fn_info(m).this.as_ref()).is_some_and(|t| t.mode == PassMode::BorrowMut);
    let mut out = classes_with(cx, writes_this);
    let seeds = fn_value_writes(cx, writes_this);
    if out.is_empty() && seeds.is_empty() {
        return out;
    }
    // The classes below each class, and the fields of a class or struct.
    let mut below: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let classes: Vec<DefId> = (0..cx.info.len() as u32)
        .map(DefId)
        .filter(|d| cx.adt(*d).is_some())
        .collect();
    for &d in &classes {
        if let Some((b, _)) = (cx.adt(d).and_then(|a| a.base)).and_then(|b| cx.class_of(b)) {
            below.entry(b).or_default().push(d);
        }
    }
    let fields = |d: DefId| -> Vec<TyId> {
        (cx.adt(d).into_iter())
            .flat_map(|a| a.fields.iter().map(|f| f.ty))
            .collect()
    };
    // The writers' fields, and what function values write (#4580). A value of a type parameter
    // is written only through a hook or a function value, which count on their own, and so is
    // whatever a function value held in a field writes: neither stands for every class.
    let mut work: Vec<TyId> = out.iter().flat_map(|&d| fields(d)).chain(seeds).collect();
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut walked: FxHashSet<DefId> = FxHashSet::default();
    let mut all = false;
    while let Some(t) = work.pop() {
        if all || !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t) {
            TyKind::Adt(d, args) => {
                work.extend(args.iter().copied());
                if let Some(e) = cx.enum_info(*d) {
                    work.extend(e.variants.iter().flat_map(|v| v.payload.iter()).copied());
                } else if cx.adt(*d).is_some() {
                    // Every class of its hierarchy: an object typed as one may be of any class
                    // below it, and a param typed as one above it may point to it.
                    let mut root = *d;
                    for _ in 0..64 {
                        match (cx.adt(root).and_then(|a| a.base)).and_then(|b| cx.class_of(b)) {
                            Some((b, _)) => root = b,
                            None => break,
                        }
                    }
                    let mut stack = vec![root];
                    while let Some(c) = stack.pop() {
                        out.insert(c);
                        if walked.insert(c) {
                            work.extend(fields(c));
                            stack.extend(below.get(&c).into_iter().flatten().copied());
                        }
                    }
                }
            }
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                work.push(*e);
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                work.extend([*a, *b]);
            }
            TyKind::Tuple(ts) => work.extend(ts.iter().copied()),
            // An interface: the types that implement it, as `local_async` reach.rs `held_types`
            // walks them. Not those of one every type implements (`any`, `unknown`: its type is a
            // type parameter): a class converted to one is shared, whose params have no attributes.
            TyKind::Dyn(iface, args) => {
                work.extend(args.iter().copied());
                let impls = cx.impls.iter().filter(|i| i.iface == *iface);
                work.extend(impls.map(|i| i.ty));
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
fn fn_value_writes(cx: &Ctx, writes_this: impl Fn(DefId) -> bool) -> Vec<TyId> {
    let named: FxHashSet<DefId> = cx.fn_values.iter().map(|(d, ..)| *d).collect();
    let mut out = vec![];
    for (i, def) in cx.defs.iter().enumerate() {
        let d = DefId(i as u32);
        let Some(Def::Fn(f)) = def else { continue };
        if cx.fn_info(d).kind != FnKind::Closure && !named.contains(&d) {
            continue;
        }
        let locals = &f.body.locals;
        let written =
            (f.params.iter()).filter(|p| locals.get(p.local.0 as usize).is_some_and(|l| l.mutable));
        out.extend(written.map(|p| p.ty));
        if let Some(t) = f.self_ty.filter(|_| writes_this(d)) {
            out.push(t);
        }
    }
    out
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
    for i in 0..cx.info.len() as u32 {
        let d = DefId(i);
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
    for (i, d) in cx.defs.iter().enumerate() {
        let Some(Def::Fn(f)) = d else {
            continue;
        };
        let d = DefId(i as u32);
        let mut s = Scan {
            cx,
            stores,
            runs: false,
            callees: vec![],
        };
        visit_ref::block(&f.body.block, &mut s);
        match s.runs {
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
