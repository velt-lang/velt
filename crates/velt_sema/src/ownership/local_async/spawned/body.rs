//! What the check of spawned calls ([`super`]) looks for in a body: the `spawn`s, the calls that
//! hand something to a task, and what a local is made with.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Pat, Stmt, StmtKind as S,
};
use crate::ownership::local_closures::walk::{self, Visit};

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

/// The local `e` is, or those the closure it makes captures.
fn read_by(cx: &Ctx, e: &Expr) -> Vec<LocalId> {
    match &e.kind {
        E::Local(l, _) => vec![*l],
        E::Closure(k) => match &cx.defs[k.0 as usize] {
            Some(Def::Fn(k)) => k.captures.iter().map(|c| c.outer).collect(),
            _ => vec![],
        },
        _ => vec![],
    }
}

/// The locals read in `e`, those captured by its closures too.
pub(super) fn locals_of(cx: &Ctx, e: &Expr) -> Vec<LocalId> {
    struct Reads<'a, 'c>(&'a Ctx<'c>, Vec<LocalId>);
    impl Visit for Reads<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            self.1.extend(read_by(self.0, e));
        }
    }
    let mut v = Reads(cx, vec![]);
    walk::expr(e, &mut v);
    v.1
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

/// The closures that the program's `spawn`s are given themselves (`spawn(async () => { … })`).
pub(in super::super) fn given_closures(cx: &Ctx) -> FxHashSet<DefId> {
    fn closures(e: &Expr, out: &mut FxHashSet<DefId>) {
        match &unshared(e).kind {
            E::Closure(c) => _ = out.insert(*c),
            E::If { then, els, .. } => {
                closures(then, out);
                closures(els, out);
            }
            E::Block(b) => b.value.iter().for_each(|v| closures(v, out)),
            _ => {}
        }
    }
    let mut out = FxHashSet::default();
    for d in cx.unit_fns() {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let mut found = vec![];
            walk::block(&f.body.block, &mut Spawns(&mut found));
            found.iter().for_each(|(e, _)| closures(e, &mut out));
        }
    }
    out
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
    /// A call of the closure by the `const` that holds it (`go()`).
    Own,
}

/// The calls of function `.0`, and those given it, a closure literal.
pub(super) struct CallsOf<'a> {
    pub of: DefId,
    /// The locals that hold it.
    pub held: Vec<LocalId>,
    pub found: &'a mut Vec<(Handing, Span)>,
}

impl Visit for CallsOf<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        {
            if matches!(unshared(e).kind, E::Closure(k) if k == self.of) {
                self.held.push(*local);
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let itself = |x: &Expr| matches!(unshared(x).kind, E::Closure(k) if k == self.of);
        match callee {
            Callee::Def(d, _) if *d == self.of => {
                self.found.push((Handing::Args(args.clone()), e.span));
            }
            _ if args.iter().any(itself) => {
                let others = args.iter().filter(|a| !itself(a)).cloned().collect();
                self.found.push((Handing::Callback(others), e.span));
            }
            Callee::Indirect(g) => match unshared(g).kind {
                E::Local(l, _) if self.held.contains(&l) => {
                    self.found.push((Handing::Own, e.span));
                }
                _ => {}
            },
            _ => {}
        }
    }
}
