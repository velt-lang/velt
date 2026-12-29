//! The errors a spawned task is known to throw, where every error is an `Error` and a promise's
//! type says no more (`throws::common`): the classes written in a `throw` or a clause of the async
//! function the `spawn` calls, or of one it calls by name. They cross to the task that awaits, so
//! `crate::weak_threads` checks them as it does the type of a promise that says its errors. What
//! only a call through a value throws is looked at when it crosses.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId,
};
use crate::weak_threads::peel;

/// A call whose promise is given to a `spawn`: the function with its type arguments (`None`: a
/// closure, whose type parameters are those of the code around it), and the local that held the
/// closure or the promise.
#[derive(Clone)]
struct Called {
    f: DefId,
    targs: Option<Vec<TyId>>,
    held: Option<LocalId>,
}

/// The calls whose promises the `spawn`s of a body are given.
#[derive(Default)]
pub(crate) struct Spawned {
    calls: Vec<(Called, Span)>,
    closures: FxHashMap<LocalId, DefId>,
    promises: FxHashMap<LocalId, Vec<Called>>,
}

impl Spawned {
    /// `local` is declared with the value `init`.
    pub(crate) fn declared(&mut self, local: LocalId, init: &Expr) {
        if let E::Closure(n) = peel(init).kind {
            self.closures.insert(local, n);
            return;
        }
        let mut made = vec![];
        self.called(init, &mut made);
        if !made.is_empty() {
            made.iter_mut().for_each(|c| c.held = Some(local));
            self.promises.insert(local, made);
        }
    }

    /// `spawn(p)` at `at`.
    pub(crate) fn spawn(&mut self, p: &Expr, at: Span) {
        let mut calls = vec![];
        self.called(p, &mut calls);
        self.calls.extend(calls.into_iter().map(|c| (c, at)));
    }

    /// The calls that made the promise `p`.
    fn called(&self, p: &Expr, out: &mut Vec<Called>) {
        match &peel(p).kind {
            E::Local(l, _) => out.extend(self.promises.get(l).into_iter().flatten().cloned()),
            E::Call { callee, args } => match callee {
                Callee::Def(d, targs) => out.push(Called {
                    f: *d,
                    targs: Some(targs.clone()),
                    held: None,
                }),
                Callee::Indirect(f) => {
                    let (n, held) = match peel(f).kind {
                        E::Closure(n) => (Some(n), None),
                        E::Local(l, _) => (self.closures.get(&l).copied(), Some(l)),
                        _ => (None, None),
                    };
                    out.extend(n.map(|f| Called {
                        f,
                        targs: None,
                        held,
                    }));
                }
                Callee::Intrinsic(
                    Intrinsic::PromiseAll | Intrinsic::PromiseWiden | Intrinsic::PromiseSame,
                ) => args.iter().for_each(|a| self.called(a, out)),
                _ => {}
            },
            E::ArrayLit(xs) => xs.iter().for_each(|x| self.called(x, out)),
            E::If { then, els, .. } => {
                self.called(then, out);
                self.called(els, out);
            }
            E::Block(b) => b.value.iter().for_each(|v| self.called(v, out)),
            _ => {}
        }
    }

    /// The errors the spawned calls are known to throw, each with its `spawn`. `assigned`: the
    /// locals given another value later, of which nothing is known.
    pub(crate) fn errors(self, cx: &mut Ctx, assigned: &FxHashSet<LocalId>) -> Vec<(TyId, Span)> {
        let mut out = vec![];
        for (c, at) in self.calls {
            if c.held.is_some_and(|l| assigned.contains(&l)) {
                continue;
            }
            let mut found = vec![];
            thrown(cx, &c, &mut FxHashSet::default(), &mut found);
            out.extend(found.into_iter().map(|t| (t, at)));
        }
        out
    }
}

/// The errors the promise of the call `c` is known to be rejected with, into `out`.
fn thrown(cx: &mut Ctx, c: &Called, seen: &mut FxHashSet<DefId>, out: &mut Vec<TyId>) {
    if !seen.insert(c.f) {
        return;
    }
    let mut found = vec![];
    if cx.try_fn(c.f).is_some_and(|f| f.is_async) {
        let written = cx.fn_info(c.f).declared_throws.and_then(|t| t.written);
        let t = written.or_else(|| cx.certain_error(c.f));
        found.extend(t.map(|t| cx.error_members(t)).unwrap_or_default());
        found.retain(|&t| !cx.ty.is_bottom(t) && !cx.hides_thrown(t) && says(cx, t));
    } else if let Some(Def::Fn(f)) = &cx.defs[c.f.0 as usize] {
        // One that returns the promise of a call; what it throws itself doesn't cross.
        let mut made = Returned::default();
        made.block(&f.body.block);
        for c in made.calls {
            thrown(cx, &c, seen, &mut found);
        }
    }
    for t in found {
        out.push(match &c.targs {
            Some(targs) => cx.subst(t, targs),
            None => t,
        });
    }
}

/// Does the class `t` say what an error of it holds? One that others extend may be one of those: it
/// is looked at when it crosses.
fn says(cx: &mut Ctx, t: TyId) -> bool {
    let class = cx.class_of(t).map(|(d, _)| d);
    let extended = |cx: &Ctx, d: DefId| {
        let all = cx.adt_defs();
        all.iter().any(|&s| s != d && cx.class_extends(s, d))
    };
    class.is_none_or(|d| !extended(cx, d)) || cx.holds_weak(t)
}

/// The calls whose promises a function returns.
#[derive(Default)]
struct Returned {
    given: Spawned,
    calls: Vec<Called>,
}

impl Returned {
    fn block(&mut self, b: &Block) {
        crate::visit_ref::block(b, self);
        if let Some(v) = &b.value {
            self.given.called(v, &mut self.calls);
        }
    }
}

impl crate::visit_ref::Visit for Returned {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Return(Some(v)) = &s.kind {
            self.given.called(v, &mut self.calls);
        }
    }

    fn expr(&mut self, _: &Expr) {}
}
