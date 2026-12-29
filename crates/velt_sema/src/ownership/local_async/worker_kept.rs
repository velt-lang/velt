//! May a promise reject ([`may_reject`])? With one error type for all its type doesn't say, so it is
//! asked of what it is made of: an async function that shows an error, or a call whose function isn't
//! known. A promise kept before is followed to what the variable is given: its `let`, what is assigned
//! and pushed to it, for a parameter what the calls of the function give. One read from an object or a
//! list may, and one of a list that is used in any other way than to push to it.
//!
//! A promise that `then`, `catch` or `finally` gives rejects with what the handlers throw, which are
//! followed the same way ([`Kept::throws`]).

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S, TyId,
    TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::worker_awaits::settling;
use super::worker_caught::{holds_promise, says_no_error};

/// May the promise `e`, in the body of `def`, reject?
pub(super) fn may_reject(cx: &Ctx, def: DefId, e: &Expr) -> bool {
    if cx.ty.promise_error(e.ty).is_none() {
        return true;
    }
    let (seen, fns) = Default::default();
    Kept { cx, seen, fns }.rejects(def, e)
}

struct Kept<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// The locals asked about, each with its function.
    seen: FxHashSet<(DefId, LocalId)>,
    /// The functions asked whether they throw.
    fns: FxHashSet<DefId>,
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
                let caught = ["promiseCatch", "promiseVoidCatch", "promiseThenElse"];
                let caught = caught.into_iter().any(is);
                if settles.is_some() {
                    let from = args.first().filter(|_| !caught);
                    return from.is_some_and(|x| self.rejects(def, x))
                        || args.iter().skip(1).any(|x| self.throws(def, x));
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
            E::Block(b) => (b.value.as_ref()).is_none_or(|x| self.rejects(def, x)),
            _ => {
                let mut found = false;
                walk::children(e, &mut |x| found = found || self.rejects(def, x));
                found
            }
        }
    }

    /// May the function `e`, given to `then`, `catch` or `finally`, throw, or give a promise that
    /// rejects? One that isn't known may.
    fn throws(&mut self, def: DefId, e: &Expr) -> bool {
        let cx = self.cx;
        match &e.kind {
            E::Lit(_) => false,
            E::Closure(d) | E::FnRef(d, _) => self.fn_throws(*d),
            // A handler kept in a variable is given in a closure that takes it first.
            E::Block(b) => (b.value.as_ref()).is_none_or(|x| self.throws(def, x)),
            E::Local(l, _) => {
                if !self.seen.insert((def, *l)) {
                    return false;
                }
                let given = given_to(cx, def, *l);
                given.is_none_or(|g| g.iter().any(|(d, x)| self.throws(*d, x)))
            }
            // Of an object or a list whose literal is known and that is only read.
            E::Field { base, .. } | E::Index { base, .. } => {
                let E::Local(l, _) = &base.kind else {
                    return true;
                };
                let given = given_to(cx, def, *l).filter(|_| only_read(cx, def, *l));
                given.is_none_or(|g| g.iter().any(|(d, x)| self.one_throws(*d, x)))
            }
            _ => self.one_throws(def, e),
        }
    }

    /// May one of the functions `e` is made of throw? None: it isn't known.
    fn one_throws(&mut self, def: DefId, e: &Expr) -> bool {
        let (mut some, mut found) = (false, false);
        walk::children(e, &mut |x| {
            if holds_fn(self.cx, x.ty) {
                some = true;
                found = found || self.throws(def, x);
            }
        });
        found || !some
    }

    fn of_std(&self, d: DefId) -> bool {
        (self.cx.try_fn(d)).is_some_and(|i| self.cx.modules[i.module].is_std)
    }

    /// Is `x` a function, or one that may be `null`, not something that holds one?
    fn is_fn(&self, x: &Expr) -> bool {
        let t = match self.cx.ty.kind(x.ty) {
            TyKind::Option(t, _) => *t,
            _ => x.ty,
        };
        matches!(
            self.cx.ty.kind(t),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        )
    }

    /// May the function `d` throw, by itself or by a function value it calls?
    fn fn_throws(&mut self, d: DefId) -> bool {
        struct Calls<'k, 'a, 'm> {
            of: &'k mut Kept<'a, 'm>,
            d: DefId,
            found: bool,
        }
        impl Visit for Calls<'_, '_, '_> {
            fn expr(&mut self, e: &Expr) {
                let E::Call { callee, args } = &e.kind else {
                    return;
                };
                // What it gives a function of std is called there (`xs.forEach(bad)`).
                let given =
                    |of: &mut Kept| args.iter().any(|x| of.is_fn(x) && of.throws(self.d, x));
                self.found = self.found
                    || match callee {
                        Callee::Def(g, _) if self.of.of_std(*g) => {
                            self.of.fn_throws(*g) || given(self.of)
                        }
                        Callee::Def(g, _) => self.of.fn_throws(*g),
                        Callee::Indirect(f) => self.of.throws(self.d, f),
                        Callee::Intrinsic(_) => given(self.of),
                        _ => true,
                    };
            }
        }
        let cx = self.cx;
        if !says_no_error(cx, d) {
            return true;
        }
        let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            return false;
        };
        if self.of_std(d) || !self.fns.insert(d) {
            return false;
        }
        let mut calls = Calls {
            of: self,
            d,
            found: false,
        };
        walk::block(&f.body.block, &mut calls);
        calls.found
    }

    /// May a promise that the local `l` of `def` holds reject?
    fn kept(&mut self, def: DefId, l: LocalId) -> bool {
        let cx = self.cx;
        if !self.seen.insert((def, l)) {
            return false;
        }
        let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] else {
            return true;
        };
        let ty = f.body.locals[l.0 as usize].ty;
        if cx.ty.promise_error(ty).is_none() && !only_pushed(cx, def, l) {
            return true;
        }
        let given = given_to(cx, def, l);
        given.is_none_or(|g| g.iter().any(|(d, x)| self.rejects(*d, x)))
    }
}

/// Is `t` a function's type, or one of an object that holds some?
fn holds_fn(cx: &Ctx, t: TyId) -> bool {
    super::types::carries_fn(cx, t)
}

/// What the local `l` of `def` is given, each with the function that is in: what its body gives it, for
/// what a closure captured what the variable is given outside, and for a parameter what the calls
/// give. `None` where something else may.
fn given_to(cx: &Ctx, def: DefId, l: LocalId) -> Option<Vec<(DefId, Expr)>> {
    let mut given = Puts::of(cx, def, l).given;
    let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] else {
        return None;
    };
    if let Some(c) = f.captures.iter().find(|c| c.inner == l) {
        given.extend(given_to(cx, made_in(cx, def)?, c.outer)?);
    } else if let Some(i) = f.params.iter().position(|p| p.local == l) {
        // A closure's captures lead its parameters.
        let i = i - f.captures.len();
        for (d, args) in calls_of(cx, def, f)? {
            given.push((d, args.get(i)?.clone()));
        }
    }
    (!given.is_empty()).then_some(given)
}

/// How a body, and each closure that captures it, uses one of its locals.
#[derive(Default)]
struct Uses {
    all: usize,
    pushes: usize,
    /// As the object or list a field or an element is read of.
    reads: usize,
    /// Writes to one, or to the variable itself, that aren't followed.
    writes: usize,
}

fn uses(cx: &Ctx, def: DefId, l: LocalId) -> Uses {
    struct In<'a, 'm>(&'a Ctx<'m>, LocalId, Uses);
    impl Visit for In<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            let is = |x: &Expr| matches!(x.kind, E::Local(l, _) if l == self.1);
            let part = |x: &Expr| match &x.kind {
                E::Field { base, .. } | E::Index { base, .. } => is(base),
                _ => false,
            };
            match &e.kind {
                E::Local(..) if is(e) => self.2.all += 1,
                E::Field { .. } | E::Index { .. } if part(e) => self.2.reads += 1,
                E::Assign { place, .. } | E::CompoundAssign { place, .. } if part(place) => {
                    self.2.writes += 1
                }
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::ArrayPush),
                    args,
                } if args.first().is_some_and(is) => self.2.pushes += 1,
                E::Closure(k) => {
                    if let Some(Some(Def::Fn(f))) = self.0.defs.get(k.0 as usize) {
                        for c in f.captures.iter().filter(|c| c.outer == self.1) {
                            let u = uses(self.0, *k, c.inner);
                            self.2.all += u.all;
                            self.2.pushes += u.pushes;
                            self.2.reads += u.reads;
                            self.2.writes += u.writes;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = In(cx, l, Uses::default());
    if let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] {
        walk::block(&f.body.block, &mut found);
    }
    found.2
}

/// Is the list `l` only pushed to, and read once?
fn only_pushed(cx: &Ctx, def: DefId, l: LocalId) -> bool {
    let u = uses(cx, def, l);
    u.writes == 0 && u.all == u.pushes + 1
}

/// Is of the object or list `l` only a field or an element read?
fn only_read(cx: &Ctx, def: DefId, l: LocalId) -> bool {
    let u = uses(cx, def, l);
    u.writes == 0 && u.all == u.reads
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
