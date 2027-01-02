//! An object that a lock's callback makes and puts into the locked value, and that a promise started there uses as
//! well (`const e = new D(); g.d = e; ps.push(late(e));`): the promise runs when the lock is released, and the object is
//! the value's then. So the promise gets a copy of its own, as of a part of the value (`super::promises`).
//!
//! An argument is copied where it is given. A closure that the promise runs (`(async () => e.l)()`, `p.then(() => e.l)`)
//! captures a copy made where the closure is: what else it captures stays as it is. One that an async closure captures of
//! the locked value itself is copied in the same way, but for a closure that changes it: what it does before its first
//! `await` is done under the lock.
//!
//! One that changes it after an `await` does so without the lock: a warning ([`Without`]).
//!
//! What a promise changes in its copy the value doesn't get, nor the promise what the callback changes later. Both are
//! warned about.

use std::collections::hash_map::Entry;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use super::regions::{Key, Regions, GIVEN, IN, MOVED};
use super::stores::{stored_closures, unshared, wrap};
use super::summary::{outer_mode, Summaries};
use super::waits;
use crate::body::places::{is_place, place_root};
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Capture, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId,
    PassMode, Stmt, StmtKind as S, UseMode,
};
use crate::visit::{self, VisitMut};
use crate::visit_ref::{self, Visit};

/// Who makes a change that only one of two objects gets: the promise, it too but for what it does before it first waits
/// (in a loop), or the callback.
#[derive(Clone, Copy)]
pub(super) enum By {
    Promise,
    NextTurn,
    Callback,
}

/// A change that only one of two objects gets: where, the variable, where the copy is made, and who makes it.
pub(super) struct Missed {
    at: Span,
    name: String,
    copied: Span,
    by: By,
}

/// A change of the locked value that an async closure makes without the lock: where, and where the closure is.
pub(super) struct Without {
    at: Span,
    made: Span,
}

/// What is known of the closures among some bodies before any of them is rewritten.
#[derive(Default)]
pub(super) struct Closures {
    asyncs: FxHashSet<DefId>,
    /// Where a closure changes a variable it captured (the one of the body that makes it).
    changes: FxHashMap<(DefId, LocalId), Span>,
    /// Where an async one may do so after an `await`.
    after_await: FxHashMap<(DefId, LocalId), Span>,
    /// What a closure only borrows: it is run before the call it is given to ends (`new Promise((r) => …)`), and what
    /// it starts is looked at in its own body.
    borrowed: FxHashSet<(DefId, LocalId)>,
    /// Async ones that get a copy of the locked value where they are made, and those that can have none
    /// (`super::waits`).
    whole: FxHashSet<DefId>,
    uncopyable: FxHashSet<DefId>,
    /// The others, when they are looked at.
    split: FxHashSet<DefId>,
    /// The closures that change a variable they captured, or what it holds, or that make closures.
    changing: FxHashSet<DefId>,
    /// Where a body calls a captured function after an `await`.
    called_after: FxHashMap<(DefId, LocalId), Span>,
    /// The variables that are called.
    called: FxHashSet<Key>,
    /// The closures that a variable is given, in an object or a list too (`const o = { f: () => … };`).
    bound: FxHashMap<Key, Vec<DefId>>,
    /// Where a closure changes what a parameter of its is.
    params: FxHashMap<DefId, (LocalId, String, Span)>,
}

impl Closures {
    pub(super) fn of(cx: &Ctx, r: &Regions, bodies: &[(DefId, FnDef)]) -> Closures {
        let mut out = Closures::default();
        // A closure, the body that makes it.
        let mut makers: FxHashMap<DefId, DefId> = FxHashMap::default();
        let mut names = vec![];
        for (d, f) in bodies {
            if cx.fn_info(*d).is_async {
                out.asyncs.insert(*d);
            }
            let borrows = |k: &&Capture| matches!(k.mode, PassMode::Borrow | PassMode::BorrowMut);
            let borrowed = f.captures.iter().filter(borrows);
            out.borrowed.extend(borrowed.map(|k| (*d, k.outer)));
            let mut found = Changes::default();
            visit_ref::block(&f.body.block, &mut found);
            let after = |at: Span| {
                let round =
                    |l: &Span| within(at, *l) && found.awaits.iter().any(|a| within(*a, *l));
                found.awaits.iter().any(|a| at.hi > a.hi) || found.loops.iter().any(round)
            };
            for &(l, at) in &found.found {
                let cap = f.captures.iter().find(|k| k.inner == l);
                if cap.is_none() && f.params.iter().any(|p| p.local == l) {
                    let name = f.body.locals[l.0 as usize].name.clone();
                    out.params.entry(*d).or_insert((l, name, at));
                }
                if let Some(k) = cap {
                    if after(at) {
                        out.after_await.entry((*d, k.outer)).or_insert(at);
                    }
                    out.changes.entry((*d, k.outer)).or_insert(at);
                }
            }
            let captured = |l: &LocalId| f.captures.iter().find(|k| k.inner == *l);
            let changed = found.found.iter().map(|(l, _)| l).chain(&found.set);
            if !found.made.is_empty() || changed.into_iter().any(|l| captured(l).is_some()) {
                out.changing.insert(*d);
            }
            for (l, at) in &found.called {
                if let (Some(k), true) = (captured(l), after(*at)) {
                    out.called_after.entry((*d, k.outer)).or_insert(*at);
                }
            }
            let called = found.called.into_iter();
            out.called.extend(called.map(|(l, _)| r.key((*d, l))));
            makers.extend(found.made.into_iter().map(|n| (n, *d)));
            for (l, of) in found.bound {
                out.bound.entry(r.key((*d, l))).or_default().extend(of);
            }
            let keys = |(l, of)| (r.key((*d, l)), r.key((*d, of)));
            names.extend(found.names.into_iter().map(keys));
        }
        // By another name too: a timer's own closure has the function in a variable of its own.
        for _ in 0..names.len().min(8) {
            for (l, of) in &names {
                if let (Some(of), false) = (out.bound.get(of).cloned(), out.bound.contains_key(l)) {
                    out.bound.insert(*l, of);
                }
            }
        }
        // What one changes that a closure in it makes, that one changes too.
        let mut todo: Vec<_> = out.changes.iter().map(|(k, at)| (*k, *at)).collect();
        while let Some(((n, l), at)) = todo.pop() {
            let Some(d) = makers.get(&n) else { continue };
            let of = bodies.iter().find(|(b, _)| b == d);
            let cap = of.and_then(|(_, f)| f.captures.iter().find(|k| k.inner == l));
            if let Some(k) = cap {
                if let Entry::Vacant(e) = out.changes.entry((*d, k.outer)) {
                    e.insert(at);
                    todo.push(((*d, k.outer), at));
                }
            }
        }
        out
    }

    /// Finds the async closures that can't be given a copy of the locked value on their way (`super::waits`), and what
    /// the others change in theirs.
    pub(super) fn find_whole(
        &mut self,
        cx: &mut Ctx,
        r: &Regions,
        s: &Summaries,
        c: DefId,
        bodies: &[(DefId, FnDef)],
    ) -> Vec<Missed> {
        let mut missed = vec![];
        // (A closure is among them after the one that makes it.)
        for (d, f) in bodies.iter().rev() {
            if *d == c || !self.asyncs.contains(d) {
                continue;
            }
            let known = waits::Known {
                fixed: &|l| self.fixed(r, *d, l),
                own: &|of| self.own(r, *d, of),
            };
            match waits::split(cx, r, s, *d, &mut f.clone(), &known) {
                Ok(left) => {
                    self.split.insert(*d);
                    let copied = left.at.unwrap_or(f.span);
                    missed.extend(left.changes.into_iter().map(|(name, at, by)| Missed {
                        at,
                        name,
                        copied,
                        by,
                    }));
                }
                Err(waits::Not::Whole) => {
                    self.whole.insert(*d);
                }
                Err(waits::Not::Uncopyable) => {
                    self.uncopyable.insert(*d);
                }
            }
        }
        missed
    }

    /// Is variable `l` of body `d` a function that changes nothing it captured, as far as is known?
    fn fixed(&self, r: &Regions, d: DefId, l: LocalId) -> bool {
        let of = self.bound.get(&r.key((d, l)));
        of.is_some_and(|of| !of.iter().any(|n| self.changing.contains(n)))
    }

    /// Is variable `l` of body `d` a closure, or this closure one, that has its copies when it waits?
    fn own(&self, r: &Regions, d: DefId, of: Result<LocalId, DefId>) -> bool {
        let fine = |n: &DefId| !self.asyncs.contains(n) || self.split.contains(n);
        match of {
            Ok(l) => {
                let of = self.bound.get(&r.key((d, l)));
                of.is_some_and(|of| of.iter().all(fine))
            }
            Err(n) => fine(&n),
        }
    }

    /// Gives those others their copies, when the stores of all bodies are checked.
    pub(super) fn split(
        &self,
        cx: &mut Ctx,
        r: &Regions,
        s: &Summaries,
        c: DefId,
        bodies: &mut [(DefId, FnDef)],
    ) {
        for (d, f) in bodies.iter_mut() {
            let not = self.whole.contains(d) || self.uncopyable.contains(d);
            if *d == c || not || !self.asyncs.contains(d) {
                continue;
            }
            let known = waits::Known {
                fixed: &|l| self.fixed(r, *d, l),
                own: &|of| self.own(r, *d, of),
            };
            let of = waits::split(cx, r, s, *d, f, &known);
            assert!(of.is_ok(), "ICE: a closure can have its copy no longer");
        }
    }
}

/// Does function `f` change what its parameter `i` is?
pub(super) fn changes_param(f: &FnDef, i: usize) -> bool {
    let Some(p) = f.params.get(f.captures.len() + i) else {
        return false;
    };
    let mut changes = Changes::default();
    visit_ref::block(&f.body.block, &mut changes);
    changes.found.iter().any(|(l, _)| *l == p.local)
}

/// The changes in a body of what its variables hold, by assignment or by a call that changes its argument, and the
/// variables it calls.
#[derive(Default)]
struct Changes {
    found: Vec<(LocalId, Span)>,
    called: Vec<(LocalId, Span)>,
    /// The variables given another value.
    set: Vec<LocalId>,
    awaits: Vec<Span>,
    loops: Vec<Span>,
    made: Vec<DefId>,
    bound: Vec<(LocalId, Vec<DefId>)>,
    declared: Vec<(LocalId, Span)>,
    /// The variables given what another one is, or a field of it.
    names: Vec<(LocalId, LocalId)>,
}

impl Visit for Changes {
    fn stmt(&mut self, s: &Stmt) {
        if matches!(s.kind, S::While { .. } | S::ForOf { .. }) {
            self.loops.push(s.span);
        }
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            self.declared.push((*local, s.span));
            let mut closures = vec![];
            stored_closures(unshared(init), &mut closures);
            if !closures.is_empty() {
                self.bound.push((*local, closures));
            } else if let (true, Some(of)) = (is_place(bare(init)), place_root(bare(init))) {
                self.names.push((*local, of));
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Await(_) => self.awaits.push(e.span),
            E::Closure(n) => self.made.push(*n),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                let whole = matches!(place.kind, E::Local(..));
                match (whole, place_root(place)) {
                    (false, Some(l)) => self.found.push((l, e.span)),
                    (true, Some(l)) => self.set.push(l),
                    _ => {}
                }
            }
            E::Call { callee, args } => {
                if let Callee::Indirect(c) = callee {
                    if let E::Local(l, _) = unshared(c).kind {
                        self.called.push((l, e.span));
                    }
                }
                let changed = args
                    .iter()
                    .filter(|a| outer_mode(a) == Some(UseMode::BorrowMut));
                let roots = changed.filter_map(place_root);
                self.found.extend(roots.map(|l| (l, e.span)));
            }
            _ => {}
        }
    }
}

/// The copies made in one body.
pub(super) struct Copies<'a> {
    pub(super) closures: &'a Closures,
    /// The variables of the body, and those made for copies.
    locals: Vec<LocalDef>,
    known: usize,
    /// What a closure is to capture in place of a variable: the closure, the variable and the copy.
    pub(super) instead: Vec<(DefId, LocalId, LocalId)>,
    /// The closures that a promise runs, to be rewritten where they are made.
    run: FxHashSet<DefId>,
    /// Those looked at.
    pub(super) made: FxHashSet<DefId>,
    /// Those made before it was known that a promise runs them.
    pub(super) later: FxHashSet<DefId>,
    /// The variables copied, and where.
    copied: Vec<(LocalId, Span)>,
    pub(super) missed: Vec<Missed>,
    pub(super) without: Vec<Without>,
}

impl<'a> Copies<'a> {
    pub(super) fn new(closures: &'a Closures, f: &FnDef) -> Self {
        Copies {
            closures,
            locals: f.body.locals.clone(),
            known: f.body.locals.len(),
            instead: vec![],
            run: FxHashSet::default(),
            later: FxHashSet::default(),
            made: FxHashSet::default(),
            copied: vec![],
            missed: vec![],
            without: vec![],
        }
    }

    /// A promise runs the closure `e` is, if it is one written there.
    pub(super) fn runs(&mut self, e: &Expr) -> bool {
        let E::Closure(n) = unshared(e).kind else {
            return false;
        };
        self.run.insert(n);
        true
    }

    /// So it does these, or code outside the lock.
    pub(super) fn run(&mut self, closures: Vec<DefId>) {
        self.run.extend(closures);
    }

    /// The closures that `e` is, a variable or a field of one: they are made before, and get their copies when all
    /// bodies are seen ([`give_copies`]). False for a function of which that isn't known.
    pub(super) fn by_name(&mut self, r: &Regions, d: DefId, e: &Expr) -> bool {
        let closures = &self.closures.bound;
        let of = match r.closures.get(&e.span) {
            Some(of) if !of.is_empty() => Some(of),
            _ => place_root(bare(e)).and_then(|l| closures.get(&r.key((d, l)))),
        };
        self.later.extend(of.into_iter().flatten());
        of.is_some()
    }

    /// The closure `n` is given what the value has too, and a promise runs it: it is told where it changes that.
    pub(super) fn param(&mut self, r: &Regions, n: DefId, copied: Span) {
        if let Some((l, name, at)) = self.closures.params.get(&n) {
            if r.get(n, *l) & GIVEN != 0 {
                self.missed.push(Missed {
                    at: *at,
                    name: name.clone(),
                    copied,
                    by: By::Promise,
                });
            }
        }
    }

    /// An async closure in a variable that is called: a promise runs it.
    pub(super) fn bound(&mut self, r: &Regions, d: DefId, s: &Stmt) {
        let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        else {
            return;
        };
        if let E::Closure(n) = unshared(init).kind {
            if self.closures.asyncs.contains(&n)
                && self.closures.called.contains(&r.key((d, *local)))
            {
                self.run.insert(n);
            }
        }
    }

    /// `e`, where it is a closure that a promise runs: with copies of what it captures of the value's.
    pub(super) fn closure(&mut self, cx: &mut Ctx, r: &Regions, d: DefId, e: &mut Expr) {
        let E::Closure(n) = e.kind else { return };
        // (An async closure may be called wherever it is kept.)
        let (run, is_async) = (self.run.remove(&n), self.closures.asyncs.contains(&n));
        if !run && !is_async || !self.made.insert(n) {
            return;
        }
        let mut stmts = vec![];
        for l in r.captures(n) {
            let b = r.get(d, l);
            let of_value = b & (IN | MOVED) != 0;
            if !of_value && b & GIVEN == 0 || of_value && !(is_async && run) {
                continue;
            }
            if self.closures.borrowed.contains(&(n, l)) {
                continue;
            }
            // A function that it calls, as a timer does, or an object with such: they have copies of their own.
            if let Some(of) = self.closures.bound.get(&r.key((d, l))) {
                self.later.extend(of);
                let after = self.closures.called_after.get(&(n, l));
                let changes = of.iter().any(|n| self.closures.changing.contains(n));
                if let (true, true, Some(&at)) = (of_value, changes, after) {
                    self.without.push(Without { at, made: e.span });
                }
                continue;
            }
            if of_value && !self.closures.whole.contains(&n) {
                let after = self.closures.after_await.get(&(n, l));
                if let (true, Some(&at)) = (self.closures.uncopyable.contains(&n), after) {
                    self.without.push(Without { at, made: e.span });
                }
                continue;
            }
            let (ty, name) = {
                let x = &self.locals[l.0 as usize];
                (x.ty, x.name.clone())
            };
            let fixed = !self.locals[l.0 as usize].boxed && !self.locals[l.0 as usize].weak;
            if !fixed
                || !cx.is_shared_value(ty)
                || cx.is_string_value(ty)
                || cx.owns_uncopyable(ty)
                || cx.holds_promise(ty)
            {
                continue;
            }
            if let Some(&at) = self.closures.changes.get(&(n, l)) {
                self.missed.push(Missed {
                    at,
                    name,
                    copied: e.span,
                    by: By::Promise,
                });
            }
            let mut init = Expr {
                kind: E::Local(l, UseMode::Borrow),
                ty,
                span: e.span,
            };
            wrap(&mut init, Intrinsic::Share);
            wrap(&mut init, Intrinsic::Transfer);
            let copy = LocalId(self.locals.len() as u32);
            self.locals.push(self.locals[l.0 as usize].clone());
            stmts.push(Stmt {
                kind: S::Let {
                    local: copy,
                    init: Some(init),
                },
                span: e.span,
            });
            self.instead.push((n, l, copy));
            self.copied.push((l, e.span));
        }
        if stmts.is_empty() {
            return;
        }
        let (ty, span) = (e.ty, e.span);
        let closure = std::mem::replace(&mut e.kind, E::Lit(crate::hir::Lit::Unit));
        let value = Expr {
            kind: closure,
            ty,
            span,
        };
        e.kind = E::Block(Block {
            stmts,
            value: Some(Box::new(value)),
            span,
        });
    }

    /// Argument `e` of the call at `at` was copied; the callee `changes` it.
    pub(super) fn argument(
        &mut self,
        (r, d): (&Regions, DefId),
        e: &Expr,
        at: Span,
        changes: bool,
    ) {
        // (Of `new Job(e)` it is `e` that the promise has a copy of.)
        let mut named = vec![];
        visit_ref::exprs_in(e, &mut |x| {
            if let E::Local(l, _) = x.kind {
                named.push(l);
            }
        });
        let Some(l) = named.into_iter().find(|l| r.get(d, *l) & GIVEN != 0) else {
            return;
        };
        if changes {
            self.missed.push(Missed {
                at,
                name: self.locals[l.0 as usize].name.clone(),
                copied: at,
                by: By::Promise,
            });
        }
        self.copied.push((l, at));
    }

    /// Gives `f`, the body, its new variables, and looks for what the callback changes after a copy.
    pub(super) fn finish(&mut self, f: &mut FnDef) {
        if self.copied.is_empty() {
            return;
        }
        let mut changes = Changes::default();
        visit_ref::block(&f.body.block, &mut changes);
        for &(l, copied) in &self.copied {
            // (Or in the next turn of a loop, of a variable from before it.)
            let round = |at: Span| {
                changes.loops.iter().any(|o| {
                    let here = changes
                        .declared
                        .iter()
                        .any(|(x, s)| *x == l && within(*s, *o));
                    within(at, *o) && within(copied, *o) && !here
                })
            };
            let later = |x: &&(LocalId, Span)| x.0 == l && (x.1.lo > copied.hi || round(x.1));
            if let Some(&(_, at)) = changes.found.iter().find(later) {
                self.missed.push(Missed {
                    at,
                    name: self.locals[l.0 as usize].name.clone(),
                    copied,
                    by: By::Callback,
                });
            }
        }
        f.body.locals.extend(self.locals.drain(self.known..));
    }
}

/// Gives the closures `later` copies of what they capture, where they are made; `done`: those that have them.
pub(super) fn give_copies(
    cx: &mut Ctx,
    r: &Regions,
    closures: &Closures,
    bodies: &mut [(DefId, FnDef)],
    mut later: FxHashSet<DefId>,
    mut done: FxHashSet<DefId>,
) -> (Vec<(DefId, LocalId, LocalId)>, Vec<Missed>) {
    struct Give<'a, 'm, 'k>(&'a mut Ctx<'m>, &'a Regions, DefId, Copies<'k>);
    impl VisitMut for Give<'_, '_, '_> {
        fn expr(&mut self, e: &mut Expr) {
            self.3.closure(self.0, self.1, self.2, e);
        }
    }
    let (mut instead, mut missed) = (vec![], vec![]);
    later.retain(|n| !done.contains(n));
    while !later.is_empty() {
        // (One of them may call another.)
        let mut more = FxHashSet::default();
        for (d, f) in bodies.iter_mut() {
            let mut copies = Copies::new(closures, f);
            copies.run = later.clone();
            copies.made = done.clone();
            let mut give = Give(cx, r, *d, copies);
            visit::block(&mut f.body.block, &mut give);
            let mut copies = give.3;
            copies.finish(f);
            instead.append(&mut copies.instead);
            missed.append(&mut copies.missed);
            more.extend(copies.later);
        }
        done.extend(later);
        more.retain(|n| !done.contains(n));
        later = more;
    }
    (instead, missed)
}

/// What a closure is to capture: the copies.
pub(super) fn capture_copies(
    r: &mut Regions,
    closures: &Closures,
    bodies: &mut [(DefId, FnDef)],
    instead: &[(DefId, LocalId, LocalId)],
) {
    for (n, old, new) in instead {
        let of = bodies.iter_mut().filter(|(d, _)| d == n);
        for k in of.flat_map(|(_, f)| f.captures.iter_mut()) {
            if k.outer == *old {
                k.outer = *new;
                r.captures_copy(*n, k.inner, (*old, *new));
            }
        }
    }
    // A variable of such closures alone reaches what they do now.
    for (k, of) in &closures.bound {
        if of.iter().any(|n| instead.iter().any(|x| x.0 == *n)) {
            r.reaches_closures(*k, of);
        }
    }
}

pub(super) fn report(cx: &mut Ctx, missed: Vec<Missed>, reported: &mut FxHashSet<Span>) {
    for m in missed {
        if !reported.insert(m.at) {
            continue;
        }
        let name = m.name;
        let msg = match m.by {
            By::Promise => format!("this changes a copy of `{name}`: the promise runs after `with` releases the lock, and `{name}` is in the locked value, which doesn't get the change"),
            By::NextTurn => format!("this changes a copy of `{name}` once the promise has waited in this loop: `with` has released the lock then, and `{name}` is in the locked value, which doesn't get the change"),
            By::Callback => format!("this changes `{name}` after a promise got its own copy of it, which doesn't have the change"),
        };
        let mut d = Diagnostic::warning(msg, m.at);
        if m.copied != m.at {
            d = d.with_label(m.copied, "the copy is made here");
        }
        cx.error(d.with_note("what a promise uses is its own, as other tasks use the locked value then: change the object before the promise is started, or change the value in a `with` of the promise's own"));
    }
}

/// Warns of the changes made without the lock.
pub(super) fn report_without(cx: &mut Ctx, without: Vec<Without>, reported: &mut FxHashSet<Span>) {
    for w in without {
        if reported.insert(w.at) {
            let msg =
                "this changes the locked value after an `await`, when `with` has released the lock";
            cx.error(
                Diagnostic::warning(msg, w.at)
                    .with_label(w.made, "the promise made here keeps running")
                    .with_note(super::AWAIT_OUTSIDE),
            );
        }
    }
}

fn within(s: Span, o: Span) -> bool {
    o.lo <= s.lo && s.hi <= o.hi
}

/// `e` without what makes it a value of a wider type.
fn bare(e: &Expr) -> &Expr {
    let mut x = unshared(e);
    while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
        x = unshared(inner);
    }
    x
}
