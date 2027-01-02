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

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use super::regions::{Key, Regions, GIVEN, IN, MOVED};
use super::stores::{unshared, wrap};
use super::summary::outer_mode;
use crate::body::places::place_root;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Capture, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId,
    PassMode, Stmt, StmtKind as S, UseMode,
};
use crate::visit_ref::{self, Visit};

/// A change that only one of two objects gets: where, the variable, where the copy is made, and whether the promise
/// makes it.
pub(super) struct Missed {
    at: Span,
    name: String,
    copied: Span,
    by_promise: bool,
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
    /// The variables that are called.
    called: FxHashSet<Key>,
}

impl Closures {
    pub(super) fn of(cx: &Ctx, r: &Regions, bodies: &[(DefId, FnDef)]) -> Closures {
        let mut out = Closures::default();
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
                if let Some(k) = cap {
                    if after(at) {
                        out.after_await.entry((*d, k.outer)).or_insert(at);
                    }
                    out.changes.entry((*d, k.outer)).or_insert(at);
                }
            }
            let called = found.called.into_iter();
            out.called.extend(called.map(|l| r.key((*d, l))));
        }
        out
    }
}

/// The changes in a body of what its variables hold, by assignment or by a call that changes its argument, and the
/// variables it calls.
#[derive(Default)]
struct Changes {
    found: Vec<(LocalId, Span)>,
    called: Vec<LocalId>,
    awaits: Vec<Span>,
    loops: Vec<Span>,
}

impl Visit for Changes {
    fn stmt(&mut self, s: &Stmt) {
        if matches!(s.kind, S::While { .. } | S::ForOf { .. }) {
            self.loops.push(s.span);
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Await(_) => self.awaits.push(e.span),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                let whole = matches!(place.kind, E::Local(..));
                if let (false, Some(l)) = (whole, place_root(place)) {
                    self.found.push((l, e.span));
                }
            }
            E::Call { callee, args } => {
                if let Callee::Indirect(c) = callee {
                    if let E::Local(l, _) = unshared(c).kind {
                        self.called.push(l);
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
    made: FxHashSet<DefId>,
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
            if let (true, Some(&at)) = (of_value, self.closures.after_await.get(&(n, l))) {
                self.without.push(Without { at, made: e.span });
                continue;
            }
            let (ty, name) = {
                let x = &self.locals[l.0 as usize];
                (x.ty, x.name.clone())
            };
            let fixed = !self.locals[l.0 as usize].boxed && !self.locals[l.0 as usize].weak;
            if !fixed || !cx.is_shared_value(ty) || cx.is_string_value(ty) || cx.owns_uncopyable(ty)
            {
                continue;
            }
            if let Some(&at) = self.closures.changes.get(&(n, l)) {
                if of_value {
                    continue;
                }
                self.missed.push(Missed {
                    at,
                    name,
                    copied: e.span,
                    by_promise: true,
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
    pub(super) fn argument(&mut self, e: &Expr, at: Span, changes: bool) {
        let Some(l) = place_root(bare(e)) else { return };
        if changes {
            self.missed.push(Missed {
                at,
                name: self.locals[l.0 as usize].name.clone(),
                copied: at,
                by_promise: true,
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
            let later = |x: &&(LocalId, Span)| x.0 == l && x.1.lo > copied.hi;
            if let Some(&(_, at)) = changes.found.iter().find(later) {
                self.missed.push(Missed {
                    at,
                    name: self.locals[l.0 as usize].name.clone(),
                    copied,
                    by_promise: false,
                });
            }
        }
        f.body.locals.extend(self.locals.drain(self.known..));
    }
}

/// What a closure is to capture: the copies.
pub(super) fn capture_copies(bodies: &mut [(DefId, FnDef)], instead: &[(DefId, LocalId, LocalId)]) {
    for (n, old, new) in instead {
        let of = bodies.iter_mut().filter(|(d, _)| d == n);
        for k in of.flat_map(|(_, f)| f.captures.iter_mut()) {
            if k.outer == *old {
                k.outer = *new;
            }
        }
    }
}

pub(super) fn report(cx: &mut Ctx, missed: Vec<Missed>, reported: &mut FxHashSet<Span>) {
    for m in missed {
        if !reported.insert(m.at) {
            continue;
        }
        let name = m.name;
        let msg = match m.by_promise {
            true => format!("this changes a copy of `{name}`: the promise runs after `with` releases the lock, and `{name}` is in the locked value, which doesn't get the change"),
            false => format!("this changes `{name}` after a promise got its own copy of it, which doesn't have the change"),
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
