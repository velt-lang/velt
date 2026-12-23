//! The instantiations of generic closures (#2860). A generic closure's value is an interface value
//! of its generic function type (hir_encodings.md "Generic function values"), and every call of it
//! is a `Callee::Dyn` call of that interface with the call's type arguments. Those calls, recorded
//! by the graph's walk, are the closure's instantiations, as direct calls are a generic function's
//! (`Graph::insts`), so `super::instances` can resolve a type the closure's type parameters stand
//! in for instead of leaving it generic, where a crossing value of it could be any closure.
//!
//! Only where the walk sees every call:
//! - the closure's enclosing function isn't generic (or there is none), so the call's type
//!   arguments are all of its instantiation;
//! - no value of the interface type, or of the implementing object type, goes into `any` (`ToAny`,
//!   a spread) or is converted to another type (a cast, an upcast), from where a call the walk
//!   doesn't see could reach it;
//! - its calls are the interface's `Dyn` calls and its bounded calls (`T extends I`), both
//!   recorded with their type arguments;
//! - no code outside every function body (module-level and field initializers, which the walk
//!   doesn't visit) calls a value of the interface type or converts one.
//!
//! Otherwise the closure keeps no instantiation and its types stay generic, as before.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::graph::Graph;

/// A call giving a generic function its type arguments: the function making it, and the types.
pub(super) type Site = (DefId, Vec<TyId>);

/// What the walk saw of generic function values' interfaces.
#[derive(Clone, Default)]
pub(super) struct DynCalls {
    /// Per interface and method slot, each `Dyn` call's function and type arguments.
    calls: FxHashMap<(DefId, u32), Vec<Site>>,
    /// Interfaces some value of which is called where the walk may not see it.
    escaped: FxHashSet<DefId>,
    /// Object types some value of which goes into `any` or is converted: a dynamic call may
    /// reach their methods with any type arguments.
    escaped_types: FxHashSet<DefId>,
    /// Closures some value of which goes into `any` or is converted (an object literal's
    /// method held in a field of its closure type).
    escaped_closures: FxHashSet<DefId>,
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::sparse::sparse! {
    DynCalls { calls, escaped, escaped_types, escaped_closures, }
}

impl DynCalls {
    /// Adds what the walk of one body saw.
    pub(super) fn add(&mut self, one: &DynCalls) {
        let DynCalls {
            calls,
            escaped,
            escaped_types,
            escaped_closures,
        } = one;
        for (slot, sites) in calls {
            let all = self.calls.entry(*slot).or_default();
            all.extend(sites.iter().cloned());
        }
        self.escaped.extend(escaped);
        self.escaped_types.extend(escaped_types);
        self.escaped_closures.extend(escaped_closures);
    }

    /// A bounded call (`r.read<Job>(j)` with `R extends Reader`) of method `slot` of interface
    /// `iface`, in function `caller`, with the method's own type arguments.
    pub(super) fn bounded(&mut self, iface: DefId, caller: DefId, slot: u32, targs: &[TyId]) {
        (self.calls.entry((iface, slot)).or_default()).push((caller, targs.to_vec()));
    }

    /// Does a value of object type `d` go into `any` or get converted (`escape`)?
    pub(super) fn type_escaped(&self, d: DefId) -> bool {
        self.escaped_types.contains(&d)
    }

    /// A `Dyn` call of method `slot` in function `caller`, of receiver type `recv`, with `targs`.
    pub(super) fn call(&mut self, cx: &Ctx, caller: DefId, recv: TyId, slot: u32, targs: &[TyId]) {
        if let TyKind::Dyn(i, _) = cx.ty.kind(recv) {
            (self.calls.entry((*i, slot)).or_default()).push((caller, targs.to_vec()));
        }
    }

    /// A value of type `ty` goes into `any` or is converted to another type: the interfaces it
    /// mentions escape, also through the fields of the objects it holds (a `(engine as any).run(…)`
    /// call reaches a generic function value in a field).
    ///
    /// Into a dynamic type (`dynamic`: `any`, `unknown`, `object`), nothing does (#2952;
    /// `docs/internals/contracts/hir_encodings.md`): a generic function value, a generic closure
    /// or a generic method runs only through `Dyn` calls of its type or calls by name, whose type
    /// arguments the walk records. Out of a dynamic type a value comes back only by a conversion
    /// to its type (`u as G`, `a as I`), and a call of a generic method or function value straight
    /// through `any` is a TypeError (#924); holding a generic function value as `any` or
    /// `Function` is refused. An object's own type arguments are what it was made with.
    pub(super) fn escape(&mut self, cx: &Ctx, ty: TyId, dynamic: bool) {
        if dynamic {
            return;
        }
        let mut seen = FxHashSet::default();
        let mut work = vec![ty];
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            cx.ty.visit(t, &mut |k| match k {
                TyKind::Dyn(i, _) => _ = self.escaped.insert(*i),
                TyKind::Closure(c) => _ = self.escaped_closures.insert(*c),
                TyKind::Adt(d, _) => {
                    self.escaped_types.insert(*d);
                    // An object type's fields are in its `DefInfo` while it is being built, a
                    // class's in its `Def` too.
                    match (&cx.defs[d.0 as usize], &cx.info[d.0 as usize]) {
                        (Some(Def::Adt(a)), _) => work.extend(a.fields.iter().map(|f| f.ty)),
                        (_, DefInfo::Adt(a)) => work.extend(a.fields.iter().map(|f| f.ty)),
                        _ => {}
                    }
                }
                _ => {}
            });
        }
    }

    /// Code outside every function body: the interfaces any of its expressions mentions escape.
    pub(super) fn finish(&mut self, cx: &Ctx) {
        let mut tys = vec![];
        let mut outside = Outside(&mut tys);
        // In a check by units, std's code the program has (`lazy_std::walks`), asked before a
        // definition is read (reading decodes it).
        for i in crate::body::lazy_std::walked_outside(cx, cx.info.len()) {
            match &cx.info[i] {
                DefInfo::Global(gi) => {
                    if let Some(init) = &gi.init {
                        walk::expr(init, &mut outside);
                    }
                }
                DefInfo::Adt(a) => {
                    for v in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        walk::expr(v, &mut outside);
                    }
                    for v in a.redefined.iter().filter_map(|r| r.init.as_ref()) {
                        walk::expr(v, &mut outside);
                    }
                }
                _ => {}
            }
        }
        for i in crate::body::lazy_std::walked_outside(cx, cx.defs.len()) {
            let Some(def) = &cx.defs[i] else {
                continue;
            };
            match def {
                Def::Global(gd) => walk::expr(&gd.init, &mut outside),
                Def::Adt(a) => {
                    for v in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        walk::expr(v, &mut outside);
                    }
                    for init in &a.inherited_inits {
                        walk::expr(&init.init, &mut outside);
                    }
                }
                _ => {}
            }
        }
        for t in tys {
            self.escape(cx, t, false);
        }
    }

    /// The instantiations a generic closure, or a generic method of an implementation, gets from
    /// the `Dyn` calls of its interface, when the walk sees every call of it (module docs): each
    /// call of its slot, with the function making it. `None` when `f` is neither, its type
    /// parameters aren't all its own (an enclosing function's, a generic implementing type's), or
    /// a call may be unseen.
    pub(super) fn sites(&self, cx: &Ctx, g: &Graph, f: DefId) -> Option<Vec<Site>> {
        let Some(Def::Fn(fd)) = &cx.defs[f.0 as usize] else {
            return None;
        };
        let kind = cx.try_fn(f).map(|i| i.kind);
        if fd.generics == 0 || !matches!(kind, Some(FnKind::Closure | FnKind::Method)) {
            return None;
        }
        if self.escaped_closures.contains(&f) {
            return None;
        }
        if kind == Some(FnKind::Closure) {
            // Its own type parameters only: an enclosing function's would need that function's
            // instantiation too.
            let enclosing = g
                .parent
                .get(&f)
                .map_or(0, |p| match &cx.defs[p.0 as usize] {
                    Some(Def::Fn(pf)) => pf.generics,
                    _ => 0,
                });
            if enclosing != 0 {
                return None;
            }
        }
        let mut slots = vec![];
        for i in &cx.impls {
            if let Some(k) = i.methods.iter().position(|&m| m == f) {
                // A generic implementing type, or one a dynamic call may reach through `any`.
                let escaped =
                    matches!(cx.ty.kind(i.ty), TyKind::Adt(d, _) if self.type_escaped(*d));
                if i.generics != 0 || escaped {
                    return None;
                }
                slots.push((i.iface, k as u32));
            }
        }
        if slots.is_empty() || slots.iter().any(|(i, _)| self.escaped.contains(i)) {
            return None;
        }
        Some(
            slots
                .iter()
                .flat_map(|s| self.calls.get(s).into_iter().flatten().cloned())
                .collect(),
        )
    }
}

/// Collects, from code outside every function body, the types whose generic function values it
/// may call where the walk doesn't see it: the receivers of its `Dyn` calls and what it converts.
struct Outside<'a>(&'a mut Vec<TyId>);

impl Visit for Outside<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Dyn { .. },
                args,
            } => self.0.extend(args.first().map(|r| r.ty)),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::ToAny | Intrinsic::SpreadObject),
                args,
            } => self.0.extend(args.iter().map(|a| a.ty)),
            E::Cast(x) | E::Upcast(x) | E::Downcast(x) => self.0.push(x.ty),
            _ => {}
        }
    }
}
