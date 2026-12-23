//! Which of the program's kept functions the workers' code may find (#5423). A worker has a copy
//! of what the installed values hold and captured, and of module state, and nothing of `main`'s
//! variables, so a call through a function value there runs a function the program keeps only when
//! one of these may hold it, in a field, an element, a map's value or a captured variable:
//! - an installed value, or a variable an installed function captured;
//! - a module variable of the program that code on the workers reads;
//! - a library's module variable that code reads (`main` may have called
//!   `lib.setHook(() => { count++; })`), for a function the program gives a library somewhere.
//!
//! A call in a library's code runs only those that got to the library too: held by what the
//! workers' code gives it or returns, by such a variable of it, or by an installed value.
//!
//! What a value may hold is known by its type; a closure written where it is given is that one
//! alone (`setTimeout(() => { … }, 0)` gives no other `() => void`). `any` and `unknown` hold
//! every function; in std's own types, and captured by a library's closure, what some code
//! converts to them. A type parameter holds the type arguments some code names. Functions made by
//! code on the workers run where it runs: this is about those it is not seen to make.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::call_sites::fn_value_type;
use super::callbacks::fits;
use super::changes::in_library;
use super::reach::open;
use super::targets::Literals;
use super::types;
use super::worker_implicit::with_bases;
use super::worker_roots::app_fn;

/// Is function `d` a library's, whose module state is not the app's to check?
pub(super) fn library_fn(cx: &Ctx, d: DefId) -> bool {
    in_library(cx, d) && !app_fn(cx, d)
}

/// What the workers' code may find (module docs).
pub(super) struct Holds {
    /// The types each function value is made as.
    made: FxHashMap<DefId, Vec<TyId>>,
    /// The closures of libraries: the type of each, and those of what it captured.
    closures: Vec<(TyId, Vec<TyId>)>,
    /// The program's closures, with the types of what each captured, until one may run on a
    /// worker: what it captured is there then too.
    captures: Vec<(DefId, Vec<TyId>)>,
    /// What installed values, their captures and the program's module variables hold.
    own: Found,
    /// What a library's module variables hold.
    kept: Found,
    /// What the workers' code lets a library find.
    found: Found,
    /// What the program's code gives a library at all, `main` too: a function in neither got to
    /// no library (std's own queues hold `() => void`s of std).
    handed: Found,
    /// The types each generic class is named with in the program's and the libraries' code.
    instances: FxHashMap<DefId, Vec<TyId>>,
    /// The types of what the program throws; for one of a dynamic type, those of what it
    /// converts to one.
    thrown: Vec<TyId>,
    /// The types of what the program converts to a dynamic value.
    converted: Vec<TyId>,
    /// The type arguments the program and its packages name.
    args: Vec<TyId>,
}

/// Which of [`Holds`]' sets.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Own,
    Kept,
    Found,
    Handed,
}

/// Types, with all they hold.
#[derive(Default)]
struct Found {
    seen: FxHashSet<(TyId, bool)>,
    fns: Vec<TyId>,
    /// Functions known one by one.
    ids: FxHashSet<DefId>,
    /// Something they hold may be anything.
    open: bool,
}

impl Holds {
    pub(super) fn new(cx: &mut Ctx, lits: &Literals) -> Holds {
        // What the program converts to `any` or `unknown`.
        let converted: Vec<TyId> = (lits.to_any().iter().copied())
            .filter(|&t| cx.dynamic(t).is_none())
            .collect();
        let Named {
            instances,
            thrown,
            args,
        } = named(cx, &converted);
        let mut made: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
        for &(g, t) in lits.made() {
            made.entry(g).or_default().push(t);
        }
        let (mut closures, mut captures) = (vec![], vec![]);
        for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
            let d = DefId(i as u32);
            let Some(Def::Fn(f)) = &cx.defs[i] else {
                continue;
            };
            if f.captures.is_empty() {
                continue;
            }
            if !library_fn(cx, d) {
                captures.push((d, captured(f).collect()));
                continue;
            }
            let params: Vec<TyId> = (f.params.iter().skip(f.captures.len()))
                .map(|p| p.ty)
                .collect();
            let std = cx.modules[cx.fn_info(d).module].is_std;
            // What std captured of a type parameter came from its caller, whose types say it.
            let held = captured(f)
                .filter(|&t| !std || !types::mentions_param(cx, t))
                .collect();
            closures.push((d, params, held));
        }
        let closures = (closures.into_iter())
            .map(|(d, params, held)| (fn_value_type(cx, d, params), held))
            .collect();
        let mut handed = handed(cx, lits, made.keys().copied());
        handed.types.extend(&thrown);
        let mut out = Holds {
            made,
            closures,
            captures,
            own: Found::default(),
            kept: Found::default(),
            found: Found::default(),
            handed: Found::default(),
            instances,
            thrown,
            converted,
            args,
        };
        // A value of a dynamic type holds what some code converted to it.
        let types = handed.types.into_iter().map(|t| (t, true)).collect();
        out.add_all(cx, types, Set::Handed);
        out.handed.ids.extend(handed.fns);
        out
    }

    /// Something that holds a value of type `t` is installed.
    pub(super) fn add_installed(&mut self, cx: &mut Ctx, t: TyId) {
        self.add_all(cx, vec![(t, false)], Set::Own);
        self.add(cx, t);
    }

    /// Function `f` is installed: what it captured is on the workers.
    pub(super) fn add_captures(&mut self, cx: &mut Ctx, f: DefId) {
        if let Some(k) = self.captures.iter().position(|(d, _)| *d == f) {
            let (_, held) = self.captures.swap_remove(k);
            let held = held.into_iter().map(|t| (t, false)).collect();
            self.add_all(cx, held, Set::Own);
        }
    }

    /// The same of every closure of the program a worker may find.
    pub(super) fn follow_captures(&mut self, cx: &mut Ctx) {
        loop {
            let all: Vec<DefId> = self.captures.iter().map(|(d, _)| *d).collect();
            let reached: Vec<DefId> = (all.into_iter())
                .filter(|&d| self.on_worker(cx, d))
                .collect();
            if reached.is_empty() {
                return;
            }
            reached.into_iter().for_each(|d| self.add_captures(cx, d));
        }
    }

    /// The workers' code reads the program's module variable of type `t`.
    pub(super) fn add_variable(&mut self, cx: &mut Ctx, t: TyId) {
        self.add_all(cx, vec![(t, false)], Set::Own);
    }

    /// A library's code may find a value of type `t`.
    pub(super) fn add(&mut self, cx: &mut Ctx, t: TyId) {
        self.add_all(cx, vec![(t, false)], Set::Found);
    }

    /// The workers' code reads a library's module variable of type `t`, or a package installed a
    /// closure that captured one; in one of std's, a value of
    /// a dynamic type (the installed values) holds what some code converted.
    pub(super) fn add_global(&mut self, cx: &mut Ctx, t: TyId, std: bool) {
        self.add_all(cx, vec![(t, std)], Set::Found);
        self.add_all(cx, vec![(t, std)], Set::Kept);
    }

    fn set(&mut self, set: Set) -> &mut Found {
        match set {
            Set::Own => &mut self.own,
            Set::Kept => &mut self.kept,
            Set::Found => &mut self.found,
            Set::Handed => &mut self.handed,
        }
    }

    /// Adds the types of `work`, and all they hold, to `set`. With each, whether a value of a dynamic type there
    /// is what some code converted to one (in a field of a std class, captured by a library's
    /// closure): elsewhere it may be anything.
    fn add_all(&mut self, cx: &mut Ctx, mut work: Vec<(TyId, bool)>, set: Set) {
        let mut found = std::mem::take(self.set(set));
        while let Some((t, converted)) = work.pop() {
            if found.open {
                break;
            }
            if !found.seen.insert((t, converted)) {
                continue;
            }
            if let TyKind::Param(_) = cx.ty.kind(t) {
                // One of the type arguments some code names.
                work.extend(self.args.iter().map(|&a| (a, true)));
                continue;
            }
            if cx.dynamic(t).is_some() {
                if !converted {
                    found.open = true;
                    break;
                }
                work.extend(self.converted.iter().map(|&c| (c, true)));
                continue;
            }
            if matches!(cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
                found.fns.push(t);
                for (c, held) in self.closures.iter().filter(|_| set != Set::Handed) {
                    if takes(cx, *c, t) {
                        work.extend(held.iter().map(|&h| (h, true)));
                    }
                }
            }
            // An object type (`{ value: T }`) is one definition for all code that writes it: it
            // is of whoever holds it.
            let converted = match cx.ty.kind(t) {
                TyKind::Adt(d, _) => (cx.adt(*d).filter(|a| a.kind != AdtKind::Anon))
                    .map_or(converted, |a| cx.scopes[a.module].is_std),
                _ => converted,
            };
            let parts = self.parts(cx, t, set);
            work.extend(parts.into_iter().map(|p| (p, converted)));
        }
        *self.set(set) = found;
    }

    /// The types of what a value of type `t` may directly be or hold: its fields, its elements,
    /// what implements the interface it is, and the classes that extend it. For what is handed to a
    /// library ([`Set::Handed`]), a library's object holds a function of the program only when the
    /// program gave it one, which counts where it did: its fields are not followed.
    fn parts(&self, cx: &mut Ctx, t: TyId, set: Set) -> Vec<TyId> {
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) => {
                let given = |cx: &Ctx, d| set == Set::Handed && library_adt(cx, d);
                let mut out = match given(cx, d) {
                    true => args,
                    false => {
                        let mut parts = types::adt_parts_below(cx, d, &args, &[]);
                        // A std class may keep its values behind an address (a channel's queue).
                        if library_adt(cx, d) {
                            parts.extend(args);
                        }
                        parts
                    }
                };
                for s in types::subclasses(cx, d) {
                    if given(cx, s) {
                        continue;
                    }
                    let generics = cx.adt(s).map_or(0, |a| a.generics.len());
                    match generics {
                        0 => out.push(cx.ty.intern(TyKind::Adt(s, vec![]))),
                        _ => out.extend(self.made_of(s)),
                    }
                }
                out
            }
            TyKind::Dyn(iface, args) => {
                let impls: Vec<_> = (cx.impls.iter())
                    .filter(|i| i.iface == iface)
                    .map(|i| (i.ty, i.generics as usize, i.iface_args.clone()))
                    .collect();
                let mut out = vec![];
                for (ty, generics, of) in impls {
                    // `StreamIterator<R> implements AsyncIterator<R, E>`: `R` is the
                    // interface's argument.
                    let mut slots = vec![None; generics];
                    for (&p, &a) in of.iter().zip(&args) {
                        cx.match_ty(p, a, &mut slots);
                    }
                    // `Keeps<T> implements Runs`: nothing here says what `T` is.
                    let unsaid = slots.iter().any(Option::is_none);
                    let ty = cx.subst_known(ty, &slots);
                    match cx.ty.kind(ty) {
                        TyKind::Adt(d, _) if unsaid || types::mentions_param(cx, ty) => {
                            out.extend(self.made_of(*d))
                        }
                        _ => out.push(ty),
                    }
                }
                out
            }
            // What a promise rejects with where no type says it (`unknown`, a library's type
            // parameter): what is thrown.
            TyKind::Promise(v, e) | TyKind::Result(v, e) if open(cx, e) => {
                let mut out = vec![v];
                out.extend(&self.thrown);
                out
            }
            // A function holds what it captured (`closures`). What it is given, returns and
            // throws counts where code on the workers calls it, returns and throws.
            TyKind::FnPtr { .. } | TyKind::Closure(_) => vec![],
            k => crate::types::contents(&k),
        }
    }

    /// The types generic class `d` is made or named with: what its type parameters are where
    /// nothing else says it.
    fn made_of(&self, d: DefId) -> Vec<TyId> {
        self.instances.get(&d).cloned().unwrap_or_default()
    }

    /// The program's code on the workers throws a value of type `t`.
    pub(super) fn add_thrown(&mut self, cx: &mut Ctx, t: TyId) {
        match cx.dynamic(t).is_some() {
            true => (self.thrown.clone().into_iter()).for_each(|t| self.add(cx, t)),
            false => self.add(cx, t),
        }
    }

    /// May the workers' code, a library's (`library`) or the program's, call the program's
    /// function `g` through a function value?
    pub(super) fn may_run(&self, cx: &mut Ctx, g: DefId, library: bool) -> bool {
        self.on_worker(cx, g)
            && (!library || self.holds(cx, Set::Found, g) && self.holds(cx, Set::Handed, g))
    }

    /// May a worker find the program's function `g`?
    fn on_worker(&self, cx: &mut Ctx, g: DefId) -> bool {
        self.holds(cx, Set::Own, g)
            || self.holds(cx, Set::Kept, g) && self.holds(cx, Set::Handed, g)
    }

    /// May a value of `set` hold the program's function `g`?
    fn holds(&self, cx: &mut Ctx, set: Set, g: DefId) -> bool {
        let found = match set {
            Set::Own => &self.own,
            Set::Kept => &self.kept,
            Set::Found => &self.found,
            Set::Handed => &self.handed,
        };
        if found.open || found.ids.contains(&g) {
            return true;
        }
        if found.fns.is_empty() {
            return false;
        }
        let own;
        let made = match self.made.get(&g) {
            Some(m) => m,
            None => {
                let params = match &cx.defs[g.0 as usize] {
                    Some(Def::Fn(f)) => f.params.iter().skip(f.captures.len()).map(|p| p.ty),
                    _ => return true,
                };
                let params = params.collect();
                own = vec![fn_value_type(cx, g, params)];
                &own
            }
        };
        (found.fns.iter()).any(|&f| made.iter().any(|&m| m == f || takes(cx, m, f)))
    }
}

/// The types of what closure `f` captured.
pub(super) fn captured(f: &FnDef) -> impl Iterator<Item = TyId> + '_ {
    (f.captures.iter()).map(|c| f.body.locals[c.inner.0 as usize].ty)
}

/// What the code of the program and its libraries names.
struct Named {
    /// The types of each generic class. One over a type parameter is left out in std's code.
    instances: FxHashMap<DefId, Vec<TyId>>,
    /// The types of what the program and its packages throw.
    thrown: Vec<TyId>,
    /// The type arguments of the program's and packages' functions and classes.
    args: Vec<TyId>,
}

fn named(cx: &Ctx, converted: &[TyId]) -> Named {
    #[derive(Default)]
    struct Types {
        all: FxHashSet<TyId>,
        thrown: Vec<TyId>,
        calls: Vec<(DefId, Vec<TyId>)>,
    }
    impl Visit for Types {
        fn expr(&mut self, e: &Expr) {
            self.all.insert(e.ty);
            match &e.kind {
                E::Throw(x) => parts(x, &mut |x| self.thrown.push(x.ty)),
                E::Call {
                    callee: Callee::Def(d, args),
                    ..
                } if !args.is_empty() => self.calls.push((*d, args.clone())),
                _ => {}
            }
        }
    }
    let (mut own, mut std) = (Types::default(), Types::default());
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        let module = (cx.try_fn(d).map(|f| f.module)).or_else(|| cx.global(d).map(|g| g.module));
        let types = match module.is_some_and(|m| cx.scopes[m].is_std) {
            true => &mut std,
            false => &mut own,
        };
        match &cx.defs[i] {
            Some(Def::Fn(f)) => walk::block(&f.body.block, types),
            Some(Def::Global(g)) => walk::expr(&g.init, types),
            _ => {}
        }
    }
    let known = |t: &TyId| cx.dynamic(*t).is_none();
    let mut thrown = own.thrown;
    if !thrown.iter().all(known) {
        thrown.retain(known);
        thrown.extend(converted);
    }
    let mut args: Vec<TyId> = (own.calls.into_iter())
        .filter(|(d, _)| cx.try_fn(*d).is_some_and(|f| !cx.scopes[f.module].is_std))
        .flat_map(|(_, args)| args)
        .collect();
    let mut instances: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    let mut seen = FxHashSet::default();
    for (types, std) in [(own.all, false), (std.all, true)] {
        let mut work: Vec<TyId> = types.into_iter().collect();
        while let Some(t) = work.pop() {
            if std && types::mentions_param(cx, t) || !seen.insert(t) {
                continue;
            }
            let k = cx.ty.kind(t);
            if let TyKind::Adt(d, of) = k {
                if !of.is_empty() {
                    instances.entry(*d).or_default().push(t);
                    if cx.adt(*d).is_some_and(|a| !cx.scopes[a.module].is_std) {
                        args.extend(of);
                    }
                }
            }
            work.extend(crate::types::contents(k));
        }
    }
    // One that is a type parameter itself stands for another of these.
    args.retain(|&t| !matches!(cx.ty.kind(t), TyKind::Param(_)));
    args.sort_unstable_by_key(|t| t.0);
    args.dedup();
    Named {
        instances,
        thrown,
        args,
    }
}

/// The types of what the program's code gives libraries, wherever it runs: as `library_gets` says
/// for the workers' code, with what its function values (`values`) and the methods of its
/// classes a library may call return.
fn handed(cx: &mut Ctx, lits: &Literals, values: impl Iterator<Item = DefId>) -> Given {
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
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        match &cx.defs[i] {
            Some(Def::Fn(f)) if !library_fn(cx, d) => {
                walk::block(&f.body.block, &mut found);
                let of = f.self_ty.filter(|&t| {
                    matches!(cx.ty.kind(t), TyKind::Adt(c, _) if called.contains(c))
                        || library_class(cx, t)
                });
                if of.is_some() {
                    out.types.extend(cx.try_fn(d).map(|f| f.ret));
                }
            }
            Some(Def::Fn(_)) => {}
            _ => {
                let own = cx.global(d).filter(|g| !cx.scopes[g.module].is_library);
                if let (Some(_), Some(Def::Global(g))) = (own, &cx.defs[i]) {
                    walk::expr(&g.init, &mut found);
                }
                if let Some(init) = own.and_then(|g| g.init.as_ref()) {
                    walk::expr(init, &mut found);
                }
            }
        }
    }
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        if let crate::defs::DefInfo::Adt(a) = &cx.info[i] {
            if !cx.scopes[a.module].is_library {
                let own = (a.fields.iter()).filter_map(|f| f.default.as_ref());
                let again = a.redefined.iter().filter_map(|r| r.init.as_ref());
                own.chain(again).for_each(|e| walk::expr(e, &mut found));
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

/// May a function made as type `made` be a value of function type `f`?
fn takes(cx: &Ctx, made: TyId, f: TyId) -> bool {
    types::mentions_param(cx, f) || types::mentions_param(cx, made) || fits(cx, made, f)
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
