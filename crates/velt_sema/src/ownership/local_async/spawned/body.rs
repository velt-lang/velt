//! What the check of spawned calls ([`super`]) looks for in a body: the `spawn`s, the calls that
//! hand something to a task, and what a local is made with.

use rustc_hash::{FxHashMap, FxHashSet};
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

/// The locals whose values are awaited in `e`.
pub(super) fn awaited_in(cx: &Ctx, e: &Expr) -> Vec<LocalId> {
    struct Awaited<'a, 'c>(&'a Ctx<'c>, Vec<LocalId>);
    impl Visit for Awaited<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            if let E::Await(x) = &e.kind {
                self.1.extend(locals_of(self.0, x));
            }
        }
    }
    let mut v = Awaited(cx, vec![]);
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
            | E::Closure(d)
            | E::FnRef(d, _) => {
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
    /// [`Callback`](Self::Callback), where the function goes by its name (`xs.map(start)`).
    Named(Vec<Expr>),
    /// A call of the closure by the `const` that holds it (`go()`).
    Own,
}

/// Does function `d` give nothing but what a call gives (`(j) => spawn(run(j))`)?
pub(super) fn gives_calls(cx: &Ctx, d: DefId) -> bool {
    struct Given<'a>(&'a mut Vec<Expr>);
    impl Visit for Given<'_> {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Return(Some(e)) = &s.kind {
                self.0.push(e.clone());
            }
        }
    }
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    let mut given: Vec<Expr> = f.body.block.value.iter().map(|e| (**e).clone()).collect();
    walk::block(&f.body.block, &mut Given(&mut given));
    (given.iter()).all(|e| matches!(unshared(e).kind, E::Call { .. }))
}

/// The closure that each local has, by the function it is in: where it is declared as that, or is a name for such a
/// local, and in the closures that capture one.
pub(super) fn closure_names(cx: &Ctx, fns: &[DefId]) -> FxHashMap<(DefId, LocalId), DefId> {
    struct Lets<'a>(&'a mut Vec<(LocalId, Expr)>, &'a mut Vec<DefId>);
    impl Visit for Lets<'_> {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let {
                local,
                init: Some(e),
            } = &s.kind
            {
                if matches!(unshared(e).kind, E::Closure(_) | E::Local(..)) {
                    self.0.push((*local, unshared(e).clone()));
                }
            }
        }
        fn expr(&mut self, e: &Expr) {
            if let E::Closure(k) = e.kind {
                self.1.push(k);
            }
        }
    }
    let mut out = FxHashMap::default();
    let mut bodies = vec![];
    for &d in fns {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let (mut lets, mut made) = (vec![], vec![]);
            walk::block(&f.body.block, &mut Lets(&mut lets, &mut made));
            bodies.push((d, lets, made));
        }
    }
    // (A name of a name of one, captured by a closure in a closure.)
    for _ in 0..4 {
        let before = out.len();
        for (d, lets, made) in &bodies {
            for (l, e) in lets {
                let of = match e.kind {
                    E::Closure(k) => Some(k),
                    E::Local(x, _) => out.get(&(*d, x)).copied(),
                    _ => None,
                };
                out.extend(of.map(|k| ((*d, *l), k)));
            }
            for k in made {
                let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] else {
                    continue;
                };
                for c in &f.captures {
                    let of = out.get(&(*d, c.outer)).copied();
                    out.extend(of.map(|of| ((*k, c.inner), of)));
                }
            }
        }
        if out.len() == before {
            break;
        }
    }
    out
}

/// The calls of function `.0`, and those given it, a closure literal.
pub(super) struct CallsOf<'a> {
    pub of: DefId,
    /// The locals that hold it.
    pub held: Vec<LocalId>,
    /// Those that have it as [`closure_names`] says: what is found by them is only warned about.
    pub named: Vec<LocalId>,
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
        let named = |x: &Expr| match unshared(x).kind {
            E::Local(l, _) => self.held.contains(&l) || self.named.contains(&l),
            E::FnRef(d, _) => d == self.of,
            // Made to pass on fewer arguments than it is given (`xs.map(start)`).
            E::Block(ref b) => {
                (b.value.iter()).any(|v| matches!(v.kind, E::Closure(k) if k == self.of))
            }
            _ => false,
        };
        if let Callee::Indirect(g) = callee {
            if matches!(unshared(g).kind, E::Local(l, _) if self.named.contains(&l)) {
                self.found.push((Handing::Args(args.clone()), e.span));
            }
        }
        match callee {
            Callee::Def(d, _) if *d == self.of => {
                self.found.push((Handing::Args(args.clone()), e.span));
            }
            _ if args.iter().any(itself) => {
                let others = args.iter().filter(|a| !itself(a)).cloned().collect();
                self.found.push((Handing::Callback(others), e.span));
            }
            _ if args.iter().any(named) => {
                let others = args.iter().filter(|a| !named(a)).cloned().collect();
                self.found.push((Handing::Named(others), e.span));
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
