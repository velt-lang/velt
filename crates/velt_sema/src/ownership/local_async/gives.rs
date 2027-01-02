//! What the program's code gives away, and to whom (`super::holds`): a function the program keeps
//! is in a library's hands only when some code gave it there.

use rustc_hash::FxHashSet;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};
use crate::WorkerClass;

use super::holds::library_fn;
use super::targets::{Literals, Read};
use super::types;
use super::worker_implicit::with_bases;

/// Walks the code of the modules `takes` says: functions, the values of module variables and of
/// fields.
pub(super) fn code(cx: &Ctx, takes: &dyn Fn(usize) -> bool, found: &mut dyn Visit) {
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        code_of(cx, DefId(i as u32), takes, found);
    }
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        fields_of(cx, DefId(i as u32), takes, found);
    }
}

/// [`code`] of the function or variable `d` alone.
pub(super) fn code_of(cx: &Ctx, d: DefId, takes: &dyn Fn(usize) -> bool, found: &mut dyn Visit) {
    let i = d.0 as usize;
    match &cx.defs[i] {
        Some(Def::Fn(f)) if cx.try_fn(d).is_none_or(|f| takes(f.module)) => {
            walk::block(&f.body.block, found)
        }
        Some(Def::Fn(_)) => {}
        _ => {
            let own = cx.global(d).filter(|g| takes(g.module));
            if let (Some(_), Some(Def::Global(g))) = (own, &cx.defs[i]) {
                walk::expr(&g.init, found);
            }
            if let Some(init) = own.and_then(|g| g.init.as_ref()) {
                walk::expr(init, found);
            }
        }
    }
}

/// [`code`] of the values type `d` gives its fields.
pub(super) fn fields_of(cx: &Ctx, d: DefId, takes: &dyn Fn(usize) -> bool, found: &mut dyn Visit) {
    if let crate::defs::DefInfo::Adt(a) = &cx.info[d.0 as usize] {
        if takes(a.module) {
            let own = (a.fields.iter()).filter_map(|f| f.default.as_ref());
            let again = a.redefined.iter().filter_map(|r| r.init.as_ref());
            own.chain(again).for_each(|e| walk::expr(e, found));
        }
    }
}

/// The types of what the program's code gives libraries, wherever it runs: as `library_gets` says
/// for the workers' code, with what its function values (`values`) and the methods of its
/// classes a library may call return.
pub(super) fn handed(cx: &mut Ctx, lits: &Literals, values: impl Iterator<Item = DefId>) -> Given {
    #[derive(Default)]
    struct Gives(Vec<(To, Given)>);
    impl Visit for Gives {
        fn expr(&mut self, e: &Expr) {
            self.0.extend(gives(e));
        }
    }
    let mut found = Gives::default();
    let mut out = Given::default();
    for d in values {
        if !library_fn(cx, d) {
            out.types.extend(cx.try_fn(d).map(|f| f.ret));
        }
    }
    let called: FxHashSet<DefId> = (cx.impls.iter())
        .filter(|i| {
            cx.iface(i.iface)
                .is_some_and(|x| cx.scopes[x.module].is_library)
        })
        .filter_map(|i| match cx.ty.kind(i.ty) {
            TyKind::Adt(d, _) => Some(*d),
            _ => None,
        })
        .collect();
    let app = |m: usize| !cx.scopes[m].is_library || cx.modules[m].worker_class == WorkerClass::App;
    code(cx, &app, &mut found);
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        if let Some(Def::Fn(f)) = &cx.defs[i] {
            let of = f.self_ty.filter(|&t| {
                !library_fn(cx, d)
                    && (matches!(cx.ty.kind(t), TyKind::Adt(c, _) if called.contains(c))
                        || library_class(cx, t))
            });
            if of.is_some() {
                out.types.extend(cx.try_fn(d).map(|f| f.ret));
            }
        }
    }
    for (to, x) in found.0 {
        if to.library(cx, lits) {
            out.types.extend(x.types);
            out.fns.extend(x.fns);
        }
    }
    out
}

/// What the program's code gives packages, wherever it runs, but for the functions given at the
/// calls `installs` (`super::traced` knows them), and what the methods return that a package may
/// call. What its function values return counts for those a package gets (`Holds::new`).
pub(super) fn handed_packages(cx: &mut Ctx, lits: &Literals, installs: &FxHashSet<Span>) -> Given {
    struct Gives<'a, 'm> {
        cx: &'a Ctx<'m>,
        installs: &'a FxHashSet<Span>,
        /// With the type of the function value called, for a call through one.
        found: Vec<(To, Option<TyId>, Given)>,
    }
    impl Visit for Gives<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            let Some((to, mut x)) = gives(e) else { return };
            if self.installs.contains(&e.span) && matches!(e.kind, E::Call { .. }) {
                x.fns.clear();
                x.types.retain(|&t| !types::fn_like(self.cx, t));
            }
            let by = match &e.kind {
                E::Call {
                    callee: Callee::Indirect(f),
                    ..
                } => Some(f.ty),
                _ => None,
            };
            self.found.push((to, by, x));
        }
    }
    let app = |m: usize| !cx.scopes[m].is_library || cx.modules[m].worker_class == WorkerClass::App;
    let mut found = Gives {
        cx,
        installs,
        found: vec![],
    };
    code(cx, &app, &mut found);
    let found = found.found;
    let package = |cx: &Ctx, m: usize| cx.scopes[m].is_library && !cx.scopes[m].is_std;
    let package_fn = |cx: &Ctx, d: DefId| {
        library_fn(cx, d) && cx.try_fn(d).is_some_and(|f| package(cx, f.module))
    };
    let package_class = |cx: &Ctx, t: TyId| match cx.ty.kind(t) {
        TyKind::Adt(d, _) => (with_bases(cx, *d).into_iter())
            .any(|c| cx.adt(c).is_some_and(|a| package(cx, a.module))),
        _ => false,
    };
    let mut out = Given::default();
    for (to, by, x) in found {
        let gets = match &to {
            To::Fn(d) => match cx.adt(*d) {
                Some(a) => package(cx, a.module),
                None => package_fn(cx, *d),
            },
            // Through a function value: one of a package's that fits.
            To::Value => match by.map(|t| cx.ty.kind(t).clone()) {
                Some(TyKind::FnPtr { params, .. }) => {
                    let fit = super::targets::program_values(cx, lits, &params, Read::Typed);
                    fit.into_iter().any(|g| package_fn(cx, g))
                }
                _ => true,
            },
            To::Thrown => false,
            To::Part(of) => of.iter().any(|&t| package_class(cx, t)),
            To::Operand(t) => cx.dynamic(*t).is_some(),
            To::Slot(callee, recv) => super::targets::targets_for(cx, lits, callee, *recv)
                .is_none_or(|t| t.iter().any(|&(g, _)| package_fn(cx, g))),
        };
        if gets {
            out.types.extend(x.types);
            out.fns.extend(x.fns);
        }
    }
    let called: FxHashSet<DefId> = (cx.impls.iter())
        .filter(|i| {
            cx.iface(i.iface)
                .is_some_and(|x| cx.scopes[x.module].is_library)
        })
        .filter_map(|i| match cx.ty.kind(i.ty) {
            TyKind::Adt(d, _) => Some(*d),
            _ => None,
        })
        .collect();
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let of = f.self_ty.filter(|&t| {
            !library_fn(cx, d)
                && (matches!(cx.ty.kind(t), TyKind::Adt(c, _) if called.contains(c))
                    || package_class(cx, t))
        });
        if of.is_some() {
            out.types.extend(cx.try_fn(d).map(|f| f.ret));
        }
    }
    out
}

/// The types of what the program's and the packages' code gives std to keep in its module
/// variables, wherever it runs. Not what a type parameter takes (`map.set(k, f)`): it stays in the
/// container, whose type says it, or std keeps it as a dynamic value.
pub(super) fn handed_std(
    cx: &mut Ctx,
    lits: &Literals,
    values: impl Iterator<Item = DefId>,
) -> Given {
    #[derive(Default)]
    struct Gives {
        direct: Vec<(DefId, Vec<Given>)>,
        other: Vec<(To, Given)>,
    }
    impl Visit for Gives {
        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Call {
                    callee: Callee::Def(d, _),
                    args,
                }
                | E::New { def: d, args, .. } => {
                    let each = args.iter().map(|a| {
                        let mut x = Given::default();
                        x.add(a);
                        x
                    });
                    self.direct.push((*d, each.collect()));
                }
                // `x.hook = f`, `x(f)`, for an `x` of a dynamic type: `x` itself is no gift.
                E::Call {
                    callee: Callee::Intrinsic(i),
                    args,
                } if !matches!(i, Intrinsic::ArrayPush) => {
                    if let [x, rest @ ..] = &args[..] {
                        let mut given = Given::default();
                        rest.iter().for_each(|a| given.add(a));
                        self.other.push((To::Operand(x.ty), given));
                    }
                }
                _ => self.other.extend(gives(e)),
            }
        }
    }
    let is_std = |cx: &Ctx, d: DefId| {
        (cx.try_fn(d).map(|f| f.module))
            .or_else(|| cx.global(d).map(|g| g.module))
            .or_else(|| cx.adt(d).map(|a| a.module))
            .is_some_and(|m| cx.scopes[m].is_std)
    };
    let mut found = Gives::default();
    let mut out = Given::default();
    for d in values.filter(|&d| !is_std(cx, d)) {
        out.types.extend(cx.try_fn(d).map(|f| f.ret));
    }
    code(cx, &|m: usize| !cx.scopes[m].is_std, &mut found);
    for (d, given) in found.direct {
        if !is_std(cx, d) {
            continue;
        }
        let f = cx.adt(d).map_or(Some(d), |a| a.ctor);
        let Some(f) = f.and_then(|f| cx.try_fn(f)) else {
            continue;
        };
        // A method's receiver is the first argument of a call, and is no gift. A constructor's
        // isn't among those of `new`.
        let this = usize::from(f.this.is_some() && cx.adt(d).is_none());
        let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
        for (x, p) in given.into_iter().skip(this).zip(params) {
            if !types::mentions_param(cx, p) {
                out.types.extend(x.types);
                out.fns.extend(x.fns);
            }
        }
    }
    for (to, x) in found.other {
        let std = match &to {
            To::Fn(d) => is_std(cx, *d),
            To::Value => true,
            To::Thrown => false,
            To::Part(of) => of.iter().any(|&t| match cx.ty.kind(t) {
                TyKind::Adt(d, _) => with_bases(cx, *d).into_iter().any(|c| is_std(cx, c)),
                _ => false,
            }),
            To::Operand(t) => cx.dynamic(*t).is_some(),
            To::Slot(callee, recv) => super::targets::targets_for(cx, lits, callee, *recv)
                .is_none_or(|t| t.iter().any(|&(g, _)| is_std(cx, g))),
        };
        if std {
            out.types.extend(x.types);
            out.fns.extend(x.fns);
        }
    }
    out
}

/// What the program gives with an expression.
#[derive(Default)]
pub(super) struct Given {
    /// The types, before a conversion.
    pub(super) types: Vec<TyId>,
    /// The functions written there.
    pub(super) fns: Vec<DefId>,
}

impl Given {
    fn add(&mut self, e: &Expr) {
        parts(e, &mut |x| match x.kind {
            E::Closure(k) | E::FnRef(k, _) => self.fns.push(k),
            _ => self.types.push(x.ty),
        });
    }
}

/// Calls `f` on what the program gives as `e`: before a conversion, and of a literal its parts
/// (`console.log(f, "a")` gives a function and a string, not an `any[]`). A literal holds none.
pub(super) fn parts(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    match &e.kind {
        E::ToDyn { expr: x, .. } | E::Upcast(x) | E::WrapSome(x) => parts(x, f),
        E::Lit(_) => {}
        E::ArrayLit(xs) | E::Tuple(xs) | E::AdtLit { fields: xs, .. } => {
            xs.iter().for_each(|x| parts(x, f))
        }
        _ => f(e),
    }
}

/// Whom an expression of the program's code gives values to.
pub(super) enum To {
    Fn(DefId),
    /// A method or a function value: the call.
    Slot(Callee, Option<TyId>),
    Value,
    /// Whoever calls the function and catches it.
    Thrown,
    /// An object's part: the types of the objects it is a part of.
    Part(Vec<TyId>),
    /// An operation on a value of this type, which may be a library's when it is dynamic
    /// (`(emitter as any).hook = f`).
    Operand(TyId),
}

impl To {
    /// May a library get it (one thrown aside)?
    pub(super) fn library(&self, cx: &mut Ctx, lits: &Literals) -> bool {
        match self {
            To::Fn(f) if cx.adt(*f).is_some() => library_adt(cx, *f),
            To::Fn(f) => library_fn(cx, *f),
            To::Value => true,
            To::Thrown => false,
            To::Part(of) => of.iter().any(|&t| library_class(cx, t)),
            To::Operand(t) => cx.dynamic(*t).is_some(),
            To::Slot(callee, recv) => super::targets::targets_for(cx, lits, callee, *recv)
                .is_none_or(|t| t.iter().any(|&(g, _)| library_fn(cx, g))),
        }
    }
}

/// The values expression `e` of the program's code gives away, by whom to.
pub(super) fn gives(e: &Expr) -> Option<(To, Given)> {
    let mut x = Given::default();
    let to = match &e.kind {
        E::Call { callee, args } => {
            args.iter().for_each(|a| x.add(a));
            match callee {
                Callee::Def(d, _) => To::Fn(*d),
                Callee::Indirect(_) => To::Value,
                Callee::Intrinsic(Intrinsic::ArrayPush) => To::Part(objects(args.first()?)),
                Callee::Intrinsic(_) => To::Operand(args.first()?.ty),
                _ => To::Slot(callee.clone(), args.first().map(|a| a.ty)),
            }
        }
        E::New { def, args, .. } => {
            args.iter().for_each(|a| x.add(a));
            To::Fn(*def)
        }
        E::Assign { place, value } => {
            x.add(value);
            To::Part(objects(place))
        }
        E::Throw(e) => {
            x.add(e);
            To::Thrown
        }
        _ => return None,
    };
    Some((to, x))
}

/// The types of the objects `e` is a part of.
fn objects(e: &Expr) -> Vec<TyId> {
    let mut out = vec![];
    let mut e = e;
    while let E::Field { base, .. }
    | E::Index { base, .. }
    | E::UnwrapSome(base, _)
    | E::Downcast(base) = &e.kind
    {
        out.push(base.ty);
        e = base;
    }
    out
}

/// Is `t` a library's class, or one that extends it?
pub(super) fn library_class(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) => with_bases(cx, *d).into_iter().any(|c| library_adt(cx, c)),
        _ => false,
    }
}

pub(super) fn library_adt(cx: &Ctx, c: DefId) -> bool {
    cx.adt(c).is_some_and(|a| cx.scopes[a.module].is_library)
}
