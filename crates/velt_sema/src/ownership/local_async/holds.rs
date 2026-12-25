//! Which of the program's kept functions the workers' code may find (#5423). A worker has a copy
//! of what the installed values hold and captured, and of module state, and nothing of `main`'s
//! variables, so a call through a function value there runs a function the program keeps only when
//! one of these may hold it, in a field, an element, a map's value or a captured variable:
//! - an installed value, or a variable an installed function captured;
//! - a module variable of the program that code on the workers reads;
//! - a library's module variable that code reads (`main` may have called
//!   `lib.setHook(() => { count++; })`), for a function the program gives a library somewhere;
//!   one of std's, for a function the program or a package gives std.
//!
//! A call in a library's code runs only those that got to the library too: held by what the
//! workers' code gives it or returns, by such a variable of it, or by an installed value.
//!
//! What a value may hold is known by its type; a closure written where it is given is that one
//! alone (`setTimeout(() => { … }, 0)` gives no other `() => void`). `any`, `unknown` and
//! `object` hold what some code converts to them ([`named`]). A type parameter holds the type arguments some
//! code names. Functions made by code on the workers run where it runs: this is about those it is
//! not seen to make.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::body::expr::any_text::TEXT_FNS;
use crate::ctx::Ctx;
use crate::hir::StmtKind as S;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::call_sites::fn_value_type;
use super::callbacks::fits;
use super::changes::in_library;
use super::gives::{code, handed, handed_packages, handed_std, library_adt, parts};
use super::graph::inspects_only;
use super::reach::open;
use super::targets::Literals;
use super::traced::Traced;
use super::types;
use super::values;
use super::worker_roots::app_fn;

/// Is function `d` a library's, whose module state is not the app's to check?
pub(super) fn library_fn(cx: &Ctx, d: DefId) -> bool {
    in_library(cx, d) && !app_fn(cx, d)
}

/// What the workers' code may find (module docs).
pub(super) struct Holds {
    /// The types each function value is made as.
    made: FxHashMap<DefId, Vec<TyId>>,
    /// The closures of libraries: the type of each, those of what it captured, and whether it is
    /// std's.
    closures: Vec<(TyId, Vec<TyId>, bool)>,
    /// The program's closures, with the types of what each captured, until one may run on a
    /// worker: what it captured is there then too.
    captures: Vec<(DefId, Vec<TyId>)>,
    /// The program's functions known to be installed one by one, with what each captured
    /// (`super::traced`).
    traced: FxHashSet<DefId>,
    /// What installed values, their captures and the program's module variables hold.
    own: Found,
    /// What a package's module variables hold.
    kept: Found,
    /// What std's module variables hold.
    kept_std: Found,
    /// What the workers' code lets a library find.
    found: Found,
    /// What the program's code gives a library at all, `main` too: a function in neither got to
    /// no library (std's own queues hold `() => void`s of std).
    handed: Found,
    /// What the program's code gives packages: what one keeps is among it.
    handed_packages: Found,
    /// What the program's and the packages' code gives std to keep.
    handed_std: Found,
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
    KeptStd,
    Found,
    Handed,
    HandedPackages,
    HandedStd,
}

/// Types, with all they hold.
#[derive(Default)]
struct Found {
    seen: FxHashSet<TyId>,
    fns: Vec<TyId>,
    /// Functions known one by one.
    ids: FxHashSet<DefId>,
}

impl Set {
    fn handed(self) -> bool {
        matches!(self, Set::Handed | Set::HandedPackages | Set::HandedStd)
    }
}

impl Holds {
    /// `installs`: the calls that install the functions `traced`, when all are known.
    pub(super) fn new(
        cx: &mut Ctx,
        lits: &Literals,
        (installs, traced): (&FxHashSet<Span>, &[Traced]),
    ) -> Holds {
        let Named {
            instances,
            thrown,
            args,
            converted,
            ..
        } = named(cx);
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
            closures.push((d, params, held, std));
        }
        let closures = (closures.into_iter())
            .map(|(d, params, held, std)| (fn_value_type(cx, d, params), held, std))
            .collect();
        let mut handed = handed(cx, lits, made.keys().copied());
        handed.types.extend(&thrown);
        let mut to_std = handed_std(cx, lits, made.keys().copied());
        to_std.types.extend(&thrown);
        let mut to_packages = handed_packages(cx, lits, installs);
        to_packages.types.extend(&thrown);
        for t in traced {
            to_packages.fns.extend(&t.fns);
            to_packages.types.extend(&t.types);
        }
        let mut values: Vec<DefId> = made.keys().copied().collect();
        values.retain(|&d| !library_fn(cx, d));
        values.sort_unstable_by_key(|d| d.0);
        let mut out = Holds {
            made,
            closures,
            captures,
            traced: FxHashSet::default(),
            own: Found::default(),
            kept: Found::default(),
            kept_std: Found::default(),
            found: Found::default(),
            handed: Found::default(),
            handed_packages: Found::default(),
            handed_std: Found::default(),
            instances,
            thrown,
            converted,
            args,
        };
        for (given, set) in [
            (handed, Set::Handed),
            (to_packages, Set::HandedPackages),
            (to_std, Set::HandedStd),
        ] {
            out.add_all(cx, given.types.into_iter().collect(), set);
            out.set(set).ids.extend(given.fns);
        }
        // A package gets what the function values it got return.
        loop {
            let (got, rest): (Vec<_>, _) =
                (values.into_iter()).partition(|&d| out.holds(cx, Set::HandedPackages, d));
            if got.is_empty() {
                break;
            }
            let rets = got.iter().filter_map(|&d| cx.try_fn(d).map(|f| f.ret));
            out.add_all(cx, rets.collect(), Set::HandedPackages);
            values = rest;
        }
        out
    }

    /// Something that holds a value of type `t` is installed.
    pub(super) fn add_installed(&mut self, cx: &mut Ctx, t: TyId) {
        self.add_all(cx, vec![t], Set::Own);
        self.add(cx, t);
    }

    /// These functions are installed, or captured by one that is, and what they captured.
    pub(super) fn add_traced(&mut self, cx: &mut Ctx, t: Traced) {
        self.traced.extend(&t.fns);
        self.own.ids.extend(&t.fns);
        self.add_all(cx, t.types, Set::Own);
    }

    /// The workers' code starts with function `f`.
    pub(super) fn add_root(&mut self, cx: &mut Ctx, f: DefId) {
        if !self.traced.contains(&f) {
            self.add_captures(cx, f);
        }
    }

    /// Function `f` is installed: what it captured is on the workers.
    pub(super) fn add_captures(&mut self, cx: &mut Ctx, f: DefId) {
        if let Some(k) = self.captures.iter().position(|(d, _)| *d == f) {
            let (_, held) = self.captures.swap_remove(k);
            self.add_all(cx, held, Set::Own);
        }
    }

    /// The same of every closure of the program a worker may find.
    pub(super) fn follow_captures(&mut self, cx: &mut Ctx) {
        loop {
            let all: Vec<DefId> = self.captures.iter().map(|(d, _)| *d).collect();
            let reached: Vec<DefId> = (all.into_iter())
                .filter(|&d| match self.traced.contains(&d) {
                    // What it captured where it is known to be installed is there already.
                    true => self.found_by_type(cx, d),
                    false => self.on_worker(cx, d),
                })
                .collect();
            if reached.is_empty() {
                return;
            }
            reached.into_iter().for_each(|d| self.add_captures(cx, d));
        }
    }

    /// The workers' code reads the program's module variable of type `t`.
    pub(super) fn add_variable(&mut self, cx: &mut Ctx, t: TyId) {
        self.add_all(cx, vec![t], Set::Own);
    }

    /// A library's code may find a value of type `t`.
    pub(super) fn add(&mut self, cx: &mut Ctx, t: TyId) {
        self.add_all(cx, vec![t], Set::Found);
    }

    /// The workers' code reads a library's module variable of type `t`, or a package installed a
    /// closure that captured one.
    pub(super) fn add_global(&mut self, cx: &mut Ctx, t: TyId, std: bool) {
        self.add_all(cx, vec![t], Set::Found);
        let kept = if std { Set::KeptStd } else { Set::Kept };
        self.add_all(cx, vec![t], kept);
    }

    fn set(&mut self, set: Set) -> &mut Found {
        match set {
            Set::Own => &mut self.own,
            Set::Kept => &mut self.kept,
            Set::KeptStd => &mut self.kept_std,
            Set::Found => &mut self.found,
            Set::Handed => &mut self.handed,
            Set::HandedPackages => &mut self.handed_packages,
            Set::HandedStd => &mut self.handed_std,
        }
    }

    /// Adds the types of `work`, and all they hold, to `set`.
    fn add_all(&mut self, cx: &mut Ctx, mut work: Vec<TyId>, set: Set) {
        let mut found = std::mem::take(self.set(set));
        // What a library's closure captured is that library's, as its module variables are.
        let mut theirs: Vec<(TyId, bool)> = vec![];
        while let Some(t) = work.pop() {
            if !found.seen.insert(t) {
                continue;
            }
            if let TyKind::Param(_) = cx.ty.kind(t) {
                // One of the type arguments some code names.
                work.extend(&self.args);
                continue;
            }
            if cx.dynamic(t).is_some() {
                work.extend(&self.converted);
                continue;
            }
            if matches!(cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
                found.fns.push(t);
                for (c, held, std) in self.closures.iter().filter(|_| !set.handed()) {
                    if takes(cx, *c, t) {
                        theirs.extend(held.iter().map(|&h| (h, *std)));
                    }
                }
                if set == Set::Found {
                    work.extend(theirs.drain(..).map(|(h, _)| h));
                }
            }
            work.extend(self.parts(cx, t, set));
        }
        *self.set(set) = found;
        for (of, std) in [(Set::Kept, false), (Set::KeptStd, true)] {
            let held: Vec<_> = (theirs.iter().filter(|x| x.1 == std))
                .map(|x| x.0)
                .collect();
            if !held.is_empty() {
                self.add_all(cx, held, of);
            }
        }
    }

    /// The types of what a value of type `t` may directly be or hold: its fields, its elements,
    /// what implements the interface it is, and the classes that extend it. For what is handed to a
    /// library ([`Set::Handed`]), a library's object holds a function of the program only when the
    /// program gave it one, which counts where it did: its fields are not followed. Nor are those
    /// of a std object handed to std.
    fn parts(&self, cx: &mut Ctx, t: TyId, set: Set) -> Vec<TyId> {
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) => {
                let given = |cx: &Ctx, d| match set {
                    Set::Handed => library_adt(cx, d),
                    Set::HandedStd => cx.adt(d).is_some_and(|a| cx.scopes[a.module].is_std),
                    _ => false,
                };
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
            || self.holds(cx, Set::Kept, g) && self.holds(cx, Set::HandedPackages, g)
            || self.holds(cx, Set::KeptStd, g) && self.holds(cx, Set::HandedStd, g)
    }

    /// [`Holds::on_worker`], also in another way than as one known to be installed?
    fn found_by_type(&self, cx: &mut Ctx, g: DefId) -> bool {
        Self::held(&self.made, &self.own, cx, g)
            || self.holds(cx, Set::Kept, g) && self.holds(cx, Set::HandedPackages, g)
            || self.holds(cx, Set::KeptStd, g) && self.holds(cx, Set::HandedStd, g)
    }

    /// May a value of `set` hold the program's function `g`?
    fn holds(&self, cx: &mut Ctx, set: Set, g: DefId) -> bool {
        let found = match set {
            Set::Own => &self.own,
            Set::Kept => &self.kept,
            Set::KeptStd => &self.kept_std,
            Set::Found => &self.found,
            Set::Handed => &self.handed,
            Set::HandedPackages => &self.handed_packages,
            Set::HandedStd => &self.handed_std,
        };
        found.ids.contains(&g) || Self::held(&self.made, found, cx, g)
    }

    /// Does one of the function types of `found` say it may hold `g`?
    fn held(made: &FxHashMap<DefId, Vec<TyId>>, found: &Found, cx: &mut Ctx, g: DefId) -> bool {
        if found.fns.is_empty() {
            return false;
        }
        let own;
        let made = match made.get(&g) {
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

/// What the program converts to dynamic values and back.
pub(super) struct Dynamic {
    /// The types of what it converts to one and may keep ([`Named::converted`]).
    pub converted: Vec<TyId>,
    /// The types it converts one to ([`Named::extracted`]).
    pub extracted: Vec<TyId>,
    /// `super::passed::taken_out`, found once per check.
    pub taken: std::cell::OnceCell<Vec<TyId>>,
}

pub(super) fn dynamic(cx: &Ctx) -> Dynamic {
    let n = named(cx);
    Dynamic {
        converted: n.converted,
        extracted: n.extracted,
        taken: std::cell::OnceCell::new(),
    }
}

/// What the code of the program and its libraries names.
struct Named {
    /// The types of each generic class. One over a type parameter is left out in std's code.
    instances: FxHashMap<DefId, Vec<TyId>>,
    /// The types of what the program and its packages throw.
    thrown: Vec<TyId>,
    /// The type arguments of the program's and packages' functions and classes.
    args: Vec<TyId>,
    /// The types of what the program converts to a dynamic value: where it is written, by an
    /// intrinsic (a generic function's value, a spread argument), and in a generic function of
    /// std's (`Object.assign(o, { cb })`), whose type parameters its caller says.
    converted: Vec<TyId>,
    /// The types a dynamic value is converted to: where it is written, in a generic function of
    /// std's, and, when the program calls through dynamic values, the parameters of what it
    /// converted to one.
    extracted: Vec<TyId>,
}

fn named(cx: &Ctx) -> Named {
    #[derive(Default)]
    struct Types {
        all: FxHashSet<TyId>,
        thrown: Vec<TyId>,
        converted: Converts,
        calls: Vec<(DefId, Vec<TyId>)>,
        extracted: Vec<TyId>,
        any_calls: bool,
    }
    impl Visit for Types {
        fn expr(&mut self, e: &Expr) {
            self.all.insert(e.ty);
            match &e.kind {
                E::Downcast(_)
                | E::Call {
                    callee: Callee::Intrinsic(I::AnyTo | I::AnyToExact),
                    ..
                } => self.extracted.push(e.ty),
                E::Call {
                    callee: Callee::Intrinsic(I::AnyCall | I::AnyApply | I::AnyApplyThis),
                    ..
                } => self.any_calls = true,
                _ => {}
            }
            match &e.kind {
                E::Throw(x) => parts(x, &mut |x| self.thrown.push(x.ty)),
                E::Call {
                    callee: Callee::Def(d, args),
                    ..
                } if !args.is_empty() => self.calls.push((*d, args.clone())),
                _ => self.converted.expr(e),
            }
        }
    }
    let texts: Vec<DefId> = (TEXT_FNS.iter()).filter_map(|f| cx.prelude_fn(f)).collect();
    let new = || Types {
        converted: Converts::new(&texts),
        ..Types::default()
    };
    let (mut own, mut std) = (new(), new());
    // std's functions that convert a value of a type parameter of theirs, and the calls that
    // give one's type parameter to another.
    let mut opens: FxHashSet<DefId> = FxHashSet::default();
    // Those that convert a dynamic value to one.
    let mut closes: FxHashSet<DefId> = FxHashSet::default();
    let mut passes: Vec<(DefId, DefId)> = vec![];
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
        // What this body of std's added.
        for t in std.converted.types.drain(..) {
            if types::mentions_param(cx, t) {
                opens.insert(d);
            }
        }
        for t in std.extracted.drain(..) {
            if types::mentions_param(cx, t) {
                closes.insert(d);
            }
        }
        for (to, args) in std.calls.drain(..) {
            if args.iter().any(|&t| types::mentions_param(cx, t)) {
                passes.push((d, to));
            }
        }
    }
    let mut grew = true;
    while grew {
        grew = false;
        for (d, to) in &passes {
            grew |= opens.contains(to) && opens.insert(*d);
            grew |= closes.contains(to) && closes.insert(*d);
        }
    }
    let mut found = Converts::new(&texts);
    code(cx, &|m| !cx.scopes[m].is_std, &mut found);
    let mut converted = found.types;
    for (_, args) in own.calls.iter().filter(|(d, _)| opens.contains(d)) {
        converted.extend(args);
    }
    converted.sort_unstable_by_key(|t| t.0);
    converted.dedup();
    converted.retain(|&t| cx.dynamic(t).is_none());
    let mut extracted = own.extracted;
    for (_, args) in own.calls.iter().filter(|(d, _)| closes.contains(d)) {
        extracted.extend(args);
    }
    if own.any_calls {
        for &t in &converted {
            extracted.extend(called_with(cx, t));
        }
    }
    extracted.sort_unstable_by_key(|t| t.0);
    extracted.dedup();
    extracted.retain(|&t| cx.dynamic(t).is_none());
    let known = |t: &TyId| cx.dynamic(*t).is_none();
    let mut thrown = own.thrown;
    if !thrown.iter().all(known) {
        thrown.retain(known);
        thrown.extend(&converted);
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
        converted,
        extracted,
    }
}

/// The types of the parameters of function type `t`, or of the methods of class `t`.
fn called_with(cx: &Ctx, t: TyId) -> Vec<TyId> {
    let params = |d: DefId| match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => f.params.iter().map(|p| p.ty).collect(),
        _ => vec![],
    };
    match cx.ty.kind(t) {
        TyKind::FnPtr { params, .. } => params.clone(),
        TyKind::Closure(d) => params(*d),
        TyKind::Adt(d, _) => (cx.adt(*d).into_iter())
            .flat_map(|a| a.methods.values().flat_map(|m| params(m.def)))
            .collect(),
        _ => vec![],
    }
}

/// The types of what a body converts to a dynamic value that may be kept.
#[derive(Default)]
struct Converts {
    types: Vec<TyId>,
    /// The conversions of a value that is only read, by address: the body stays as it is while
    /// it is walked.
    read: FxHashSet<usize>,
    /// std's functions that write the text of an `any`.
    texts: Vec<DefId>,
}

impl Converts {
    fn new(texts: &[DefId]) -> Converts {
        Converts {
            texts: texts.to_vec(),
            ..Converts::default()
        }
    }

    /// Is `e` the text of a dynamic value (`String(x)`, a template literal's part)?
    fn writes_text(&self, e: &Expr) -> bool {
        matches!(&e.kind, E::Call { callee: Callee::Def(d, _), .. } if self.texts.contains(d))
    }

    /// The conversion `e`, if it is one, is of a value that is only read.
    fn only_read(&mut self, e: &Expr) {
        if let E::ToDyn { .. } = e.kind {
            self.read.insert(std::ptr::from_ref(e).addr());
        }
    }
}

impl Visit for Converts {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::ToDyn { expr, .. } if !self.read.remove(&std::ptr::from_ref(e).addr()) => {
                self.types.push(expr.ty)
            }
            E::Call {
                callee: Callee::Intrinsic(I::ToAny | I::SpreadParam | I::SpreadObject),
                args,
            } => self.types.extend(args.iter().map(|a| a.ty)),
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } if inspects_only(*i)
                || matches!(i, I::ToString | I::ConcatToString | I::Print | I::PrintErr) =>
            {
                args.iter().for_each(|a| self.only_read(a))
            }
            E::Call { args, .. } if self.writes_text(e) => {
                args.iter().for_each(|a| self.only_read(a))
            }
            // `{ const <text> = x as any; anyString(<text>, at) }`: nothing else reads it.
            E::Block(b) => {
                if let ([s], Some(v)) = (&b.stmts[..], &b.value) {
                    if let S::Let { init: Some(x), .. } = &s.kind {
                        if self.writes_text(v) {
                            self.only_read(x);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// May what a function of type `made` returns be what one of type `f` returns: `() => u8[]` is no
/// `() => string`? A promise's value isn't compared (an adapter may resolve with another one).
fn returns(cx: &Ctx, made: TyId, f: TyId) -> bool {
    match (cx.ty.kind(made), cx.ty.kind(f)) {
        (TyKind::FnPtr { ret: a, .. }, TyKind::FnPtr { ret: b, .. }) => {
            matches!(cx.ty.kind(*a), TyKind::Promise(..)) || super::passed::related(cx, *a, *b, 0)
        }
        _ => true,
    }
}

/// May a function made as type `made` be a value of function type `f`? One of the two may be over
/// type parameters (a handler installed by a generic function): then their parameters say it.
fn takes(cx: &Ctx, made: TyId, f: TyId) -> bool {
    if !types::mentions_param(cx, f) && !types::mentions_param(cx, made) {
        return fits(cx, made, f) && returns(cx, made, f);
    }
    match (cx.ty.kind(made), cx.ty.kind(f)) {
        (
            TyKind::FnPtr {
                params: ps,
                rest: false,
                ..
            },
            TyKind::FnPtr {
                params: want,
                rest: false,
                ..
            },
        ) => values::fits(cx, ps, want, true, false),
        _ => true,
    }
}
