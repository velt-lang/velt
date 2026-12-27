//! May a promise reject ([`may_reject`])? With one error type for all its type doesn't say, so it is
//! asked of what it is made of: an async function that shows an error, or a call whose function isn't
//! known. A promise kept before is followed to what the variable is given: its `let`, what is assigned
//! and pushed to it, for a parameter what the calls of the function give. One read from an object or a
//! list may.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::worker_awaits::settling;
use super::worker_caught::{holds_promise, says_no_error};

/// May the promise `e`, in the body of `def`, reject?
pub(super) fn may_reject(cx: &Ctx, def: DefId, e: &Expr) -> bool {
    if cx.ty.promise_error(e.ty).is_none() {
        return true;
    }
    let seen = FxHashSet::default();
    Kept { cx, seen }.rejects(def, e)
}

struct Kept<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// The locals asked about, each with its function.
    seen: FxHashSet<(DefId, LocalId)>,
}

impl<'a> Kept<'a, '_> {
    /// May a promise that `e`, in the body of `def`, makes or holds reject?
    fn rejects(&mut self, def: DefId, e: &Expr) -> bool {
        let cx = self.cx;
        match cx.ty.promise_error(e.ty) {
            Some(t) if !cx.no_errors(t) => return true,
            Some(t) if t == cx.ty.never => return false,
            _ => {}
        }
        match &e.kind {
            E::Call { callee, args } => {
                let settles = settling(cx, callee);
                let is = |name: &str| settles.is_some_and(|s| s.starts_with(name));
                if is("promiseAllSettled") {
                    return false;
                }
                // What the handlers given to it throw; a caught error is gone.
                let caught = is("promiseCatch") || is("promiseVoidCatch");
                if settles.is_some() {
                    let from = args.first().filter(|_| !caught);
                    return from.is_some_and(|x| self.rejects(def, x))
                        || args.iter().skip(1).any(|x| self.handler_throws(def, x));
                }
                let throws = match callee {
                    Callee::Def(d, _) => !says_no_error(cx, *d),
                    Callee::Intrinsic(_) => false,
                    _ => true,
                };
                throws || args.iter().any(|x| self.rejects(def, x))
            }
            E::Local(l, _) => holds_promise(cx, e.ty) && self.kept(def, *l),
            E::Field { .. } | E::Index { .. } | E::Global(_) => holds_promise(cx, e.ty),
            E::Closure(_) => false,
            _ => {
                let mut found = false;
                walk::children(e, &mut |x| found = found || self.rejects(def, x));
                found
            }
        }
    }

    /// May the function `e`, given to `then`, `catch` or `finally`, throw, or give a promise that rejects?
    fn handler_throws(&mut self, def: DefId, e: &Expr) -> bool {
        struct Fns(Vec<DefId>);
        impl Visit for Fns {
            fn expr(&mut self, e: &Expr) {
                if let E::Closure(d) | E::FnRef(d, _) = &e.kind {
                    self.0.push(*d);
                }
            }
        }
        if let E::Local(l, _) = &e.kind {
            let first = self.seen.insert((def, *l));
            let puts = Puts::of(self.cx, def, *l);
            let mut given = puts.given.iter();
            return first && given.any(|(d, x)| self.handler_throws(*d, x));
        }
        let mut fns = Fns(vec![]);
        walk::expr(e, &mut fns);
        match fns.0.is_empty() {
            true => !matches!(e.kind, E::Lit(_)),
            false => fns.0.iter().any(|&d| !says_no_error(self.cx, d)),
        }
    }

    /// May a promise that the local `l` of `def` holds reject?
    fn kept(&mut self, def: DefId, l: LocalId) -> bool {
        let cx = self.cx;
        if !self.seen.insert((def, l)) {
            return false;
        }
        let puts = Puts::of(cx, def, l);
        if puts.given.iter().any(|(d, x)| self.rejects(*d, x)) {
            return true;
        }
        let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] else {
            return true;
        };
        if let Some(c) = f.captures.iter().find(|c| c.inner == l) {
            return made_in(cx, def).is_none_or(|d| self.kept(d, c.outer));
        }
        let Some(i) = f.params.iter().position(|p| p.local == l) else {
            return puts.given.is_empty();
        };
        let calls = calls_of(cx, def, f);
        calls.is_none_or(|calls| {
            // A closure's captures lead its parameters.
            let i = i - f.captures.len();
            let mut given = calls.iter().map(|(d, args)| (*d, args.get(i)));
            given.any(|(d, x)| x.is_none_or(|x| self.rejects(d, x)))
        })
    }
}

/// What a body gives one of its locals.
struct Puts<'a, 'm> {
    cx: &'a Ctx<'m>,
    local: LocalId,
    def: DefId,
    /// Its `let`'s value, what is assigned and what is pushed to it, each with the function it is
    /// in: a closure may too.
    given: Vec<(DefId, Expr)>,
}

impl<'a, 'm> Puts<'a, 'm> {
    fn of(cx: &'a Ctx<'m>, def: DefId, local: LocalId) -> Self {
        let mut puts = Puts {
            cx,
            local,
            def,
            given: vec![],
        };
        if let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] {
            walk::block(&f.body.block, &mut puts);
        }
        puts
    }

    fn is(&self, e: &Expr) -> bool {
        matches!(e.kind, E::Local(l, _) if l == self.local)
    }
}

impl Visit for Puts<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        {
            if *local == self.local {
                self.given.push((self.def, e.clone()));
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } if self.is(place) => {
                self.given.push((self.def, (**value).clone()))
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::ArrayPush),
                args,
            } if args.first().is_some_and(|a| self.is(a)) => {
                (self.given).extend(args.iter().skip(1).map(|x| (self.def, x.clone())))
            }
            E::Closure(k) => {
                if let Some(Some(Def::Fn(f))) = self.cx.defs.get(k.0 as usize) {
                    for c in f.captures.iter().filter(|c| c.outer == self.local) {
                        self.given.extend(Puts::of(self.cx, *k, c.inner).given);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Each body the program has, with the function it is of.
fn bodies<'a>(cx: &'a Ctx<'_>) -> impl Iterator<Item = (DefId, &'a FnDef)> {
    let walked = crate::body::lazy_std::walked(cx, cx.defs.len());
    walked.into_iter().filter_map(|i| match &cx.defs[i] {
        Some(Def::Fn(f)) => Some((DefId(i as u32), f)),
        _ => None,
    })
}

/// The function whose body makes the closure `d`.
fn made_in(cx: &Ctx, d: DefId) -> Option<DefId> {
    struct Makes(DefId, bool);
    impl Visit for Makes {
        fn expr(&mut self, e: &Expr) {
            self.1 |= matches!(e.kind, E::Closure(k) if k == self.0);
        }
    }
    let mut all = bodies(cx);
    let found = all.find(|(_, f)| {
        let mut makes = Makes(d, false);
        walk::block(&f.body.block, &mut makes);
        makes.1
    });
    found.map(|(d, _)| d)
}

/// The arguments of each call of `d`, with the function it is in; `None` where it may be called
/// elsewhere too: it is used as a value, through a class it is a method of, or an interface.
fn calls_of(cx: &Ctx, d: DefId, f: &FnDef) -> Option<Vec<(DefId, Vec<Expr>)>> {
    struct Calls {
        of: DefId,
        /// The local that holds it, a closure.
        held: Option<LocalId>,
        args: Vec<Vec<Expr>>,
        /// Uses, and those that are calls.
        used: usize,
        called: usize,
    }
    impl Visit for Calls {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let {
                local,
                init: Some(e),
            } = &s.kind
            {
                if matches!(e.kind, E::Closure(k) if k == self.of) {
                    self.held = Some(*local);
                    self.called += 1;
                }
            }
        }
        fn expr(&mut self, e: &Expr) {
            let held = |e: &Expr| matches!(e.kind, E::Local(l, _) if Some(l) == self.held);
            match &e.kind {
                E::FnRef(k, _) | E::Closure(k) if *k == self.of => self.used += 1,
                E::Local(..) if held(e) => self.used += 1,
                E::Call { callee, args } => match callee {
                    Callee::Def(k, _) if *k == self.of => self.args.push(args.clone()),
                    Callee::Indirect(x) if held(x) => {
                        self.called += 1;
                        self.args.push(args.clone());
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    let in_table = |x: &Option<Def>| matches!(x, Some(Def::Adt(a)) if a.vtable.contains(&d));
    if f.self_ty.is_some() && (cx.defs.iter().any(in_table) || implements(cx, d)) {
        return None;
    }
    let mut out = vec![];
    for (caller, body) in bodies(cx) {
        let mut calls = Calls {
            of: d,
            held: None,
            args: vec![],
            used: 0,
            called: 0,
        };
        walk::block(&body.body.block, &mut calls);
        let captured = |k: &Expr| match k.kind {
            E::Closure(k) => match &cx.defs[k.0 as usize] {
                Some(Def::Fn(c)) => c.captures.iter().any(|c| Some(c.outer) == calls.held),
                _ => true,
            },
            _ => false,
        };
        let mut leaves = Any(&captured, false);
        if calls.held.is_some() {
            walk::block(&body.body.block, &mut leaves);
        }
        if calls.used > calls.called || leaves.1 {
            return None;
        }
        out.extend(calls.args.into_iter().map(|args| (caller, args)));
    }
    Some(out)
}

/// Is one of the expressions such?
struct Any<'f>(&'f dyn Fn(&Expr) -> bool, bool);

impl Visit for Any<'_> {
    fn expr(&mut self, e: &Expr) {
        self.1 |= (self.0)(e);
    }
}

/// Is the method `d` one a class has for an interface?
fn implements(cx: &Ctx, d: DefId) -> bool {
    cx.impls.iter().any(|i| i.methods.contains(&d))
}
