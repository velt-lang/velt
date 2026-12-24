//! What the check of spawned calls ([`super`]) looks for in a body: the `spawn`s, the calls that
//! hand something to a task, and what a local is made with.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, Stmt, StmtKind as S,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::changes::in_library;
use super::super::reach::bindings;
use super::unshared;

/// The module variable place `e` is a part of.
pub(super) fn module_part(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Global(g) => Some(*g),
        E::Field { base, .. } | E::Index { base, .. } => module_part(base),
        E::UnwrapSome(x, _) | E::Downcast(x) => module_part(x),
        _ => None,
    }
}

/// Is module variable `g` read outside of the call at `at` in `f`?
pub(super) fn read_elsewhere(cx: &Ctx, f: &FnDef, g: DefId, at: Span) -> bool {
    struct Reads(DefId, Span, bool);
    impl Visit for Reads {
        fn expr(&mut self, e: &Expr) {
            let inside =
                e.span.file == self.1.file && self.1.lo <= e.span.lo && e.span.hi <= self.1.hi;
            self.2 |= matches!(e.kind, E::Global(x) if x == self.0) && !inside;
        }
    }
    let mut r = Reads(g, at, false);
    walk::block(&f.body.block, &mut r);
    let own = |d: &DefId| !in_library(cx, *d);
    for d in cx.unit_fns().into_iter().filter(own) {
        if r.2 {
            break;
        }
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            walk::block(&f.body.block, &mut r);
        }
    }
    r.2
}

/// How a value is used after a call ([`super::uses::Uses::after`]).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Used {
    After,
    /// Out of what holds it ([`super::uses::Uses::through`]).
    Through,
    /// Only by the next turn of the loop, which gives it to another task.
    NextTurn,
}

/// The locals statement `s` declares.
pub(super) fn declared(s: &Stmt, out: &mut Vec<LocalId>) {
    match &s.kind {
        S::Let { local, .. } => out.push(*local),
        S::LetPat { pat, .. } | S::ForOf { binding: pat, .. } => pattern_locals(pat, out),
        _ => {}
    }
}

fn pattern_locals(p: &Pat, out: &mut Vec<LocalId>) {
    out.extend(bindings(p));
}

/// What local `.0` is declared with.
pub(super) struct InitOf<'a>(pub LocalId, pub &'a mut Option<Expr>);

impl Visit for InitOf<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let { local, init, .. } = &s.kind {
            if *local == self.0 {
                *self.1 = init.clone();
            }
        }
    }
}

/// The locals assigned as a whole, and where.
pub(super) struct Assigned<'a>(pub &'a mut Vec<(LocalId, Span)>);

impl Visit for Assigned<'_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.0.push((l, e.span));
            }
        }
    }
}

/// The values a body returns.
pub(super) struct Returned<'a>(pub &'a mut Vec<Expr>);

impl Visit for Returned<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Return(Some(e)) = &s.kind {
            self.0.push(e.clone());
        }
    }
}

/// The operands of a body's `spawn`s, each with the whole call's span.
pub(super) struct Spawns<'a>(pub &'a mut Vec<(Expr, Span)>);

impl Visit for Spawns<'_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Call {
            callee: Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled),
            args,
        } = &e.kind
        {
            if let Some(p) = args.first() {
                self.0.push((p.clone(), e.span));
            }
        }
    }
}

/// The functions a body calls by name, and the closures it makes.
pub(super) struct Called<'a>(pub &'a mut FxHashSet<DefId>);

impl Visit for Called<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Def(d, _),
                ..
            }
            | E::Closure(d) => {
                self.0.insert(*d);
            }
            _ => {}
        }
    }
}

/// How a call hands arguments to a function that hands them to a task.
pub(super) enum Handing {
    /// A call of it.
    Args(Vec<Expr>),
    /// A call of a library's function given it, a closure (`xs.map((x) => spawn(work(x)))`): the
    /// other arguments.
    Callback(Vec<Expr>),
}

/// The calls of function `.0`, and those given it, a closure literal.
pub(super) struct CallsOf<'a>(pub DefId, pub &'a mut Vec<(Handing, Span)>);

impl Visit for CallsOf<'_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let itself = |x: &Expr| matches!(unshared(x).kind, E::Closure(k) if k == self.0);
        match callee {
            Callee::Def(d, _) if *d == self.0 => {
                self.1.push((Handing::Args(args.clone()), e.span));
            }
            _ if args.iter().any(itself) => {
                let others = args.iter().filter(|a| !itself(a)).cloned().collect();
                self.1.push((Handing::Callback(others), e.span));
            }
            _ => {}
        }
    }
}
