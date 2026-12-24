//! The program's closures that never become a function value another part of the program can
//! hold (#4855): each is only called where it is written (`(() => …)()`), passed as a lock's
//! callback (`m.with(…)`, `l.read(…)`), or bound to a local that is only called (`const f = () =>
//! …; f()`). A function value crossing to another task whose closure can't be traced is matched
//! by its type against the closures it may be (`crate::unshared_locks`); a contained closure is
//! never such a value, so it stays out of that match. Anything else a closure is used for (an
//! argument, a field, an array element, a return, an assignment, a capture by another closure)
//! lets it go anywhere, and it counts.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S,
};
use crate::weak_threads::peel;

/// The contained closures of the program's own code (std's closures are never matched).
pub(crate) fn contained(cx: &Ctx) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    for i in cx.unit_base as usize..cx.defs.len() {
        let d = DefId(i as u32);
        let std = cx.try_fn(d).is_none_or(|f| cx.scopes[f.module].is_std);
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        if std {
            continue;
        }
        let mut uses = Uses::default();
        crate::visit_ref::block(&f.body.block, &mut uses);
        // A local captured by a closure made here goes where that closure goes.
        for c in &uses.made {
            if let Some(Def::Fn(g)) = &cx.defs[c.0 as usize] {
                uses.captured.extend(g.captures.iter().map(|k| k.outer));
            }
        }
        out.extend(uses.called_here);
        for (l, n) in uses.bound {
            let only_called = uses.all.get(&l) == uses.called.get(&l);
            if only_called && !uses.captured.contains(&l) {
                out.insert(n);
            }
        }
    }
    out
}

/// What a body does with its closures and locals.
#[derive(Default)]
struct Uses {
    /// Closures written in the body.
    made: Vec<DefId>,
    /// Closures called where written, or passed as a lock's callback.
    called_here: Vec<DefId>,
    /// Locals declared with a closure literal, and the closure.
    bound: Vec<(LocalId, DefId)>,
    /// How often each local is used, and how often as the function a call calls.
    all: FxHashMap<LocalId, usize>,
    called: FxHashMap<LocalId, usize>,
    /// Locals closures made here capture.
    captured: FxHashSet<LocalId>,
}

impl crate::visit_ref::Visit for Uses {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if let E::Closure(n) = peel(init).kind {
                self.bound.push((*local, n));
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Closure(n) => self.made.push(*n),
            E::Local(l, _) => *self.all.entry(*l).or_default() += 1,
            E::Call {
                callee: Callee::Indirect(c),
                ..
            } => match peel(c).kind {
                E::Closure(n) => self.called_here.push(n),
                E::Local(l, _) => *self.called.entry(l).or_default() += 1,
                _ => {}
            },
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::MutexWith | Intrinsic::LockRead),
                args,
            } => {
                if let Some(E::Closure(n)) = args.get(1).map(|f| &peel(f).kind) {
                    self.called_here.push(*n);
                }
            }
            _ => {}
        }
    }
}
