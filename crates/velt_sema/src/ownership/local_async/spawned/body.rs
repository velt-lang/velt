//! What the check of spawned calls ([`super`]) reads of a body: whether a value is used after a
//! call, the calls that hand something to a task, and what a local is made with.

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

/// Is local `l` used after the call at `at`: later in the body, or by the loop around the call,
/// when it was made outside of that?
pub(super) fn used_after(cx: &Ctx, f: &FnDef, l: LocalId, at: Span) -> bool {
    let mut u = Uses {
        cx,
        l,
        at,
        inside: 0,
        passed: false,
        used: false,
        looped: false,
    };
    walk::block(&f.body.block, &mut u);
    u.used || u.looped
}

struct Uses<'a, 'c> {
    cx: &'a Ctx<'c>,
    l: LocalId,
    at: Span,
    /// The expressions of the call itself still to come: they are walked after it.
    inside: usize,
    passed: bool,
    used: bool,
    looped: bool,
}

impl Visit for Uses<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if matches!(s.kind, S::While { .. } | S::ForOf { .. }) {
            let mut seen = InLoop {
                l: self.l,
                at: self.at,
                call: false,
                made: false,
            };
            match &s.kind {
                S::While { body, .. } => walk::block(body, &mut seen),
                S::ForOf {
                    binding: pat, body, ..
                } => {
                    let mut own = vec![];
                    pattern_locals(pat, &mut own);
                    seen.made = own.contains(&self.l);
                    walk::block(body, &mut seen);
                }
                _ => {}
            }
            self.looped |= seen.call && !seen.made;
        }
    }

    fn expr(&mut self, e: &Expr) {
        if self.inside > 0 {
            self.inside -= 1;
            return;
        }
        if e.span == self.at && is_call(e) && !self.passed {
            let mut n = Count(0);
            walk::expr(e, &mut n);
            self.inside = n.0 - 1;
            self.passed = true;
            return;
        }
        if !self.passed {
            return;
        }
        match &e.kind {
            E::Local(x, _) => self.used |= *x == self.l,
            E::Closure(k) => {
                if let Some(Def::Fn(k)) = &self.cx.defs[k.0 as usize] {
                    self.used |= k.captures.iter().any(|c| c.outer == self.l);
                }
            }
            _ => {}
        }
    }
}

fn is_call(e: &Expr) -> bool {
    matches!(e.kind, E::Call { .. })
}

struct Count(usize);

impl Visit for Count {
    fn expr(&mut self, _: &Expr) {
        self.0 += 1;
    }
}

/// Whether a loop's body has the call at `at`, and declares `l`.
struct InLoop {
    l: LocalId,
    at: Span,
    call: bool,
    made: bool,
}

impl Visit for InLoop {
    fn stmt(&mut self, s: &Stmt) {
        let mut own = vec![];
        declared(s, &mut own);
        self.made |= own.contains(&self.l);
    }

    fn expr(&mut self, e: &Expr) {
        self.call |= e.span == self.at && is_call(e);
    }
}

/// The locals statement `s` declares.
fn declared(s: &Stmt, out: &mut Vec<LocalId>) {
    match &s.kind {
        S::Let { local, .. } => out.push(*local),
        S::LetPat { pat, .. } | S::ForOf { binding: pat, .. } => pattern_locals(pat, out),
        _ => {}
    }
}

fn pattern_locals(p: &Pat, out: &mut Vec<LocalId>) {
    out.extend(bindings(p));
}

/// The locals a body declares, in order.
pub(super) struct Lets<'a>(pub &'a mut Vec<LocalId>);

impl Visit for Lets<'_> {
    fn stmt(&mut self, s: &Stmt) {
        declared(s, self.0);
    }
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
