//! What happens in a body that may change a value ([`super::changes`]): its writes, its calls and
//! the closures it makes.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Stmt, StmtKind as S,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::reach::plain;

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

/// Those of `f`; `certain`: only what every way through it comes to.
pub(super) fn of(cx: &mut Ctx, f: &FnDef, certain: bool) -> Vec<Event> {
    if certain {
        return always(cx, f);
    }
    let mut events = vec![];
    walk::block(&f.body.block, &mut Events(&mut events));
    events
}

/// May the call of `callee` change what its argument `a` holds, not that alone? A library's method changes
/// what it is called on, an array's its elements.
pub(super) fn deep(cx: &Ctx, callee: &Callee, a: &Expr) -> bool {
    let part = !matches!(a.kind, E::Local(..));
    match callee {
        Callee::Def(d, _) => !super::changes::in_library(cx, *d) || part,
        Callee::Intrinsic(_) => part,
        _ => true,
    }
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

/// What happens on every way through the body of `f`: what stands before anything that may leave it, in no
/// branch, no loop and no closure. Not a generator's, which runs as far as it is asked.
pub(super) fn always(cx: &mut Ctx, f: &FnDef) -> Vec<Event> {
    let mut all = Always {
        cx,
        found: vec![],
        on: !f.is_generator,
    };
    all.block(&f.body.block);
    all.found
}

struct Always<'a, 'c> {
    cx: &'a mut Ctx<'c>,
    found: Vec<Event>,
    /// Is what comes next certain to run?
    on: bool,
}

impl Always<'_, '_> {
    fn block(&mut self, b: &Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
        b.value.iter().for_each(|v| self.expr(v));
    }

    fn stmt(&mut self, s: &Stmt) {
        if !self.on {
            return;
        }
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| self.expr(e)),
            S::Expr(e) => self.expr(e),
            S::LetPat { init: e, .. }
            | S::ForOf { iter: e, .. }
            | S::If { cond: e, .. }
            | S::While { cond: e, .. } => self.expr(e),
            S::Return(e) => e.iter().for_each(|e| self.expr(e)),
            S::Block(b) => self.block(b),
            // (Its body may end at any call.)
            S::Try { .. } | S::Break(_) | S::Continue(_) => {}
        }
        if self.on {
            let mut v = Leaves(self.cx, false);
            walk::stmt(s, &mut v);
            self.on = !v.1;
        }
    }

    /// In the order it is evaluated: each part, then what is done with them.
    fn expr(&mut self, e: &Expr) {
        if !self.on {
            return;
        }
        match &e.kind {
            E::Block(b) => self.block(b),
            E::If { cond: x, .. } | E::Logical { lhs: x, .. } | E::Match { scrutinee: x, .. } => {
                self.expr(x);
                if self.on {
                    let mut v = Leaves(self.cx, false);
                    walk::expr(e, &mut v);
                    self.on = !v.1;
                }
            }
            E::Closure(_) => {}
            _ => {
                walk::children(e, &mut |x| self.expr(x));
                if self.on {
                    Events(&mut self.found).expr(e);
                    self.on = !may_stop(self.cx, e);
                }
            }
        }
    }
}

/// May the code after something in what is walked not run?
struct Leaves<'a, 'c>(&'a mut Ctx<'c>, bool);

impl Visit for Leaves<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        self.1 |= matches!(
            s.kind,
            S::Return(_) | S::Break(_) | S::Continue(_) | S::Try { .. }
        );
    }

    fn expr(&mut self, e: &Expr) {
        self.1 = self.1 || may_stop(self.0, e);
    }
}

/// May the code after `e`, once its parts are evaluated, not run: as it throws, gives back nothing, waits, or is
/// not known?
fn may_stop(cx: &mut Ctx, e: &Expr) -> bool {
    use Intrinsic as I;
    match &e.kind {
        E::Throw(_) | E::Await(_) | E::New { .. } => true,
        // (Of a value that isn't there.)
        E::UnwrapSome(..) | E::Downcast(_) | E::UnwrapVariant { .. } | E::Index { .. } => true,
        E::Call { .. } if e.ty == cx.ty.never => true,
        E::Call { callee, args } => match callee {
            Callee::Def(d, _) => {
                let never = cx.ty.never;
                cx.fn_info(*d).throws.is_some_and(|t| t != never)
            }
            Callee::Intrinsic(
                I::Share
                | I::ArrayLen
                | I::ArrayPush
                | I::ArrayWithCapacity
                | I::IsNull
                | I::IsNullish
                | I::Same
                | I::Truthy,
            ) => false,
            Callee::Intrinsic(_) => !plain(cx, e.ty) || args.iter().any(|a| !plain(cx, a.ty)),
            _ => true,
        },
        _ => false,
    }
}
