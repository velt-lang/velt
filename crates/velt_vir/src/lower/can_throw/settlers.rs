//! Who may reject a promise its program settles by hand (promises.rs). std gives both kinds a promise
//! that never rejects where nobody can (std/lang/promise/settle.velt `settlement`):
//!
//! - `new Promise(executor)` may reject where the executor reads the `reject` it is given, or may
//!   throw.
//! - `Promise.withResolvers()` may where some code reads the `reject` of such an object, or gives the
//!   object to code that can't be seen to leave it alone: makes it an `any` or another type, hands
//!   it to an operation of the compiler's or to a generic function.

use rustc_hash::FxHashSet;
use velt_common::std_item;
use velt_sema::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, LocalId, Param, Pat,
    PatKind, Program, TyId, TyKind,
};

use super::promises::Walked;

/// std's functions that make such promises.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Makers {
    /// `new Promise` with an executor that takes a `reject`, and with one that doesn't.
    new: Option<DefId>,
    resolving: Option<DefId>,
    with_resolvers: Option<DefId>,
    /// The promise of a block that somebody may reject: its value type is found here, not by who
    /// calls it.
    pub settled: Option<DefId>,
}

impl Makers {
    pub(super) fn of(p: &Program) -> Makers {
        let find = |name: &str| {
            let at = (p.defs.iter()).position(|d| matches!(d, Def::Fn(f) if f.name == name));
            at.map(|i| DefId(i as u32))
        };
        Makers {
            new: find(std_item!(prelude_promise, "promiseNew")),
            resolving: find(std_item!(prelude_promise, "promiseNewResolving")),
            with_resolvers: find(std_item!(prelude_promise, "promiseWithResolvers")),
            settled: find(std_item!(lang_promise_settle, "settled")),
        }
    }
}

/// The `reject` of the function `f`, as an executor (`None`: it names none); a rest parameter in
/// place of `resolve` holds it too.
pub(super) fn reject_param(p: &Program, f: &FnDef) -> Option<LocalId> {
    let own = f.params.get(f.captures.len()..)?;
    let rest = |x: &&Param| !matches!(p.types.kind(x.ty), TyKind::FnPtr { .. });
    own.get(1).or(own.first().filter(rest)).map(|p| p.local)
}

/// The value type of the promise in an object as `Promise.withResolvers()` gives it, and the place of
/// its `reject`: by the names of its fields, whatever type of the program's it has.
fn settlers(p: &Program, t: TyId) -> Option<(TyId, u32)> {
    let t = match p.types.kind(t) {
        TyKind::Option(x, _) | TyKind::Shared(x) => *x,
        _ => t,
    };
    let TyKind::Adt(d, args) = p.types.kind(t) else {
        return None;
    };
    let Def::Adt(a) = p.def(*d) else { return None };
    if a.fields.len() != 3 || a.kind == AdtKind::Class {
        return None;
    }
    let at = |name: &str| a.fields.iter().position(|f| f.name == name);
    let (promise, reject) = (at("promise")?, at("reject")?);
    at("resolve")?;
    let TyKind::Promise(v, _) = p.types.kind(a.fields[promise].ty) else {
        return None;
    };
    let v = match p.types.kind(*v) {
        TyKind::Param(i) => args.get(*i as usize).copied().unwrap_or(*v),
        _ => *v,
    };
    Some((v, reject as u32))
}

impl Walked {
    /// Notes what `e` itself does with a promise's settlers.
    pub(super) fn settling(&mut self, p: &Program, e: &Expr) {
        let m = self.makers;
        if let E::Call {
            callee: Callee::Def(d, targs),
            args,
        } = &e.kind
        {
            let new = [m.new, m.resolving].contains(&Some(*d));
            if let (true, Some(&t)) = (new, targs.first()) {
                self.executors.push((t, args.first().and_then(literal)));
            }
        }
        if m.with_resolvers.is_none() {
            return;
        }
        match &e.kind {
            E::Field { base, index, .. } => {
                if let Some((v, _)) = settlers(p, base.ty).filter(|(_, r)| r == index) {
                    self.value(&p.types, v);
                }
            }
            E::ToDyn { expr: x, .. } | E::Upcast(x) | E::Downcast(x) | E::Cast(x) => {
                self.leaves(p, x.ty);
            }
            E::New { type_args, .. } => {
                type_args.iter().for_each(|&t| self.leaves(p, t));
            }
            E::FnRef(_, type_args) => {
                type_args.iter().for_each(|&t| self.leaves(p, t));
            }
            E::Match { scrutinee, arms } => {
                arms.iter()
                    .for_each(|a| self.taken_apart(p, scrutinee.ty, &a.pat));
            }
            E::Call { callee, args } => match callee {
                Callee::Def(d, targs) if m.with_resolvers != Some(*d) => {
                    targs.iter().for_each(|&t| self.leaves(p, t));
                }
                Callee::Intrinsic(i) if !keeps(*i) => {
                    args.iter().for_each(|a| self.leaves(p, a.ty));
                }
                Callee::Dyn {
                    method_type_args: targs,
                    ..
                }
                | Callee::ParamMethod {
                    method_type_args: targs,
                    ..
                } => targs.iter().for_each(|&t| self.leaves(p, t)),
                _ => {}
            },
            _ => {}
        }
    }

    /// Pattern `pat` takes a value of type `t` apart.
    pub(super) fn taken_apart(&mut self, p: &Program, t: TyId, pat: &Pat) {
        if self.makers.with_resolvers.is_none() {
            return;
        }
        match (&pat.kind, settlers(p, t)) {
            (PatKind::Wildcard | PatKind::Binding(..) | PatKind::None | PatKind::Lit(_), _) => {}
            (PatKind::Some(x), _) => {
                let t = match p.types.kind(t) {
                    TyKind::Option(x, _) => *x,
                    _ => t,
                };
                self.taken_apart(p, t, x);
            }
            (PatKind::Adt { fields }, Some((v, reject))) => {
                let takes =
                    |(i, x): &(u32, Pat)| *i == reject && !matches!(x.kind, PatKind::Wildcard);
                if fields.iter().any(takes) {
                    self.value(&p.types, v);
                }
            }
            _ => self.leaves(p, t),
        }
    }

    /// An object of type `t` is seen as another type.
    pub(super) fn viewed(&mut self, p: &Program, t: TyId) {
        if self.makers.with_resolvers.is_some() {
            self.leaves(p, t);
        }
    }

    /// A value of type `t` goes where its parts can't be followed.
    fn leaves(&mut self, p: &Program, t: TyId) {
        self.leaves_in(p, t, true, &mut FxHashSet::default());
    }

    /// `own`: `t` is written with the type parameters of the body it is in.
    fn leaves_in(&mut self, p: &Program, t: TyId, own: bool, seen: &mut FxHashSet<TyId>) {
        if !seen.insert(t) {
            return;
        }
        if let Some((v, _)) = settlers(p, t) {
            match own || !p.types.may_mention(v, velt_sema::hir::Mentions::PARAM) {
                true => self.value(&p.types, v),
                false => self.any = true,
            }
            return;
        }
        match p.types.kind(t) {
            TyKind::Adt(d, args) => {
                args.iter().for_each(|&a| self.leaves_in(p, a, own, seen));
                match p.def(*d) {
                    Def::Adt(a) => {
                        (a.fields.iter()).for_each(|f| self.leaves_in(p, f.ty, false, seen));
                    }
                    Def::Enum(e) => {
                        let parts = e.variants.iter().flat_map(|v| &v.payload);
                        parts.for_each(|&t| self.leaves_in(p, t, false, seen));
                    }
                    _ => {}
                }
            }
            TyKind::Dyn(_, xs) | TyKind::Tuple(xs) => {
                xs.iter().for_each(|&x| self.leaves_in(p, x, own, seen));
            }
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Promise(x, _) => {
                self.leaves_in(p, *x, own, seen);
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) => {
                self.leaves_in(p, *a, own, seen);
                self.leaves_in(p, *b, own, seen);
            }
            _ => {}
        }
    }
}

/// The function of the arrow literal `e`, as an executor is written.
fn literal(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Closure(d) => Some(*d),
        _ => None,
    }
}

/// Is `i` one that only moves, shares or copies its operands, or puts one into an array?
pub(super) fn keeps(i: I) -> bool {
    matches!(
        i,
        I::Share | I::Transfer | I::Clone | I::NeedsDrop | I::ArrayPush | I::SharedNew
    )
}
