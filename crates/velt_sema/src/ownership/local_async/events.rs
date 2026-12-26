//! What happens in a body that may change a value ([`super::changes`]): its writes, its calls and
//! the closures it makes.

use velt_common::Span;

use crate::hir::{Callee, DefId, Expr, ExprKind as E};
use crate::ownership::local_closures::walk::Visit;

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
