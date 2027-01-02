//! What happens in a body that may change a value ([`super::changes`]): its writes, its calls and
//! the closures it makes.

use velt_common::Span;

use crate::hir::{Block, Callee, DefId, Expr, ExprKind as E, Stmt, StmtKind as S};
use crate::ownership::local_closures::walk::{self, Visit};

/// What happens in a body, in the order it is written.
pub(super) enum Event {
    /// A place assigned (not a whole local).
    Write(Expr, Span),
    /// A call, with its arguments (`this` first for a method).
    Call(Callee, Vec<Expr>, Span),
    /// `new C(args)`: its constructor runs with `args` after its `this`.
    New(DefId, Vec<Expr>, Span),
    /// A closure made here.
    Closure(DefId),
}

pub(super) struct Events<'a>(pub &'a mut Vec<Event>);

impl Visit for Events<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if !matches!(place.kind, E::Local(..)) {
                    self.0.push(Event::Write((**place).clone(), e.span));
                }
            }
            E::Call { callee, args } => {
                self.0
                    .push(Event::Call(callee.clone(), args.clone(), e.span));
            }
            E::Closure(k) => self.0.push(Event::Closure(*k)),
            E::New { def, args, .. } => self.0.push(Event::New(*def, args.clone(), e.span)),
            _ => {}
        }
    }
}

/// What happens on every way through `body`: what stands before anything that may leave it, in no branch, no
/// loop and no closure.
pub(super) fn always(body: &Block) -> Vec<Event> {
    let mut all = Always(vec![]);
    all.block(body);
    all.0
}

struct Always(Vec<Event>);

impl Always {
    /// Whether the code after `b` runs whenever it does.
    fn block(&mut self, b: &Block) -> bool {
        let on = b.stmts.iter().all(|s| self.stmt(s));
        if let Some(v) = b.value.as_ref().filter(|_| on) {
            self.expr(v);
        }
        on
    }

    /// [`block`](Self::block) of a statement.
    fn stmt(&mut self, s: &Stmt) -> bool {
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| self.expr(e)),
            S::Expr(e) => self.expr(e),
            S::LetPat { init: e, .. }
            | S::ForOf { iter: e, .. }
            | S::If { cond: e, .. }
            | S::While { cond: e, .. } => self.expr(e),
            S::Return(e) => e.iter().for_each(|e| self.expr(e)),
            S::Block(b) => return self.block(b),
            // (Its body may end at any call.)
            S::Try { .. } | S::Break(_) | S::Continue(_) => {}
        }
        !leaves(s)
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Block(b) => {
                self.block(b);
            }
            E::If { cond: x, .. } | E::Logical { lhs: x, .. } | E::Match { scrutinee: x, .. } => {
                self.expr(x);
            }
            E::Closure(_) => {}
            _ => {
                walk::children(e, &mut |x| self.expr(x));
                Events(&mut self.0).expr(e);
            }
        }
    }
}

/// May statement `s` leave the code around it?
fn leaves(s: &Stmt) -> bool {
    struct Leaves(bool);
    impl Visit for Leaves {
        fn stmt(&mut self, s: &Stmt) {
            self.0 |= matches!(
                s.kind,
                S::Return(_) | S::Break(_) | S::Continue(_) | S::Try { .. }
            );
        }
        fn expr(&mut self, e: &Expr) {
            self.0 |= matches!(e.kind, E::Throw(_));
        }
    }
    let mut v = Leaves(false);
    walk::stmt(s, &mut v);
    v.0
}
