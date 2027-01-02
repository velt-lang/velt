//! What the lock checks go by, for a reload that leaves them out (`crate::kept_checks`): what each
//! function says of locks, and all that runs below their callbacks.

use rustc_hash::{FxHashMap, FxHashSet};

use super::facts::{Facts, FactsOf, Method};
use super::locked_props;
use crate::any_iface_sites::Instance;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as E, TyId, TyKind};
use crate::ownership::locked::hidden::Hidden;

/// One thing a body says that the lock checks go by wherever they look, beside what they find below a
/// callback (`crate::kept_checks`).
#[derive(Clone, Copy)]
pub(crate) enum LockFact<'a> {
    /// It takes a lock, with this callback.
    With {
        callback: &'a hir::Expr,
        method: Method,
    },
    /// It takes one with this closure or function, which may be std's code taking it.
    Callback(DefId),
    /// It makes this closure, or takes this function as a value.
    Makes(DefId),
    /// It gives a function to another, as argument `arg`; `None`: one not known here.
    Gives {
        to: DefId,
        arg: usize,
        given: Option<DefId>,
    },
    /// It stores a function in a field of this name.
    Stores {
        field: &'a str,
        given: Option<DefId>,
    },
    /// It converts an `any` to `ty`. A conversion in a generic function is one to what it is instantiated
    /// with, however it is called: what a type parameter stands for there is said by its callers alone, so
    /// one that is about them is about the function too, `within`.
    Views { within: Option<DefId>, ty: TyId },
    /// It instantiates generic code, std's (`of_std`) or the program's.
    Instance {
        of_std: bool,
        instance: Instance<'a>,
    },
    /// It converts a value to `any` (no `to`), an `any` to a type (no `from`), or one type to another.
    Converts {
        from: Option<TyId>,
        to: Option<TyId>,
    },
    /// It writes a field of this object type.
    Writes(DefId),
}

/// Calls `say` with each [`LockFact`] of function `d`, some more than once.
pub(crate) fn each_lock_fact(cx: &mut Ctx, d: DefId, say: &mut dyn FnMut(&Ctx, LockFact)) {
    let assigned = crate::assigned_fields::assigned_in(cx, d);
    crate::any_iface_sites::each_instance(cx, d, &mut |cx, of_std, instance| {
        say(cx, LockFact::Instance { of_std, instance });
    });
    let Some(hir::Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return;
    };
    let cx = &*cx;
    let std = cx.modules[cx.fn_info(d).module].is_std;
    let hidden = Hidden::default();
    let mut v = FactsOf::new(cx, std, &hidden);
    crate::visit_ref::block(&f.body.block, &mut v);
    for (callback, _, method) in &v.withs {
        let method = *method;
        say(cx, LockFact::With { callback, method });
    }
    for c in &v.callbacks {
        say(cx, LockFact::Callback(*c));
    }
    for c in &v.facts.made {
        say(cx, LockFact::Makes(*c));
    }
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let hir::Callee::Def(to, _) = *callee else {
            return;
        };
        for (arg, a) in args.iter().enumerate() {
            let given = match (&a.kind, cx.ty.kind(a.ty)) {
                (E::Closure(c) | E::FnRef(c, _), _) | (_, TyKind::Closure(c)) => Some(*c),
                (_, TyKind::FnPtr { .. }) => None,
                _ => continue,
            };
            say(cx, LockFact::Gives { to, arg, given });
        }
    });
    v.given
        .each(&mut |field, given| say(cx, LockFact::Stores { field, given }));
    let within = |t: TyId| cx.ty.mentions_param(t).then_some(d);
    v.uses.each_view(&mut |ty| {
        let within = within(ty);
        say(cx, LockFact::Views { within, ty });
    });
    v.proxies
        .each(&mut |from, to| say(cx, LockFact::Converts { from, to }));
    for t in assigned {
        say(cx, LockFact::Writes(t));
    }
}

/// The functions C calls, on any thread: module state is refused in them as below a lock.
pub(crate) fn called_by_c(cx: &Ctx) -> Vec<DefId> {
    let mut out: Vec<DefId> = cx
        .c_exports
        .iter()
        .filter(|e| !e.first)
        .map(|e| e.def)
        .collect();
    out.extend(cx.c_thunks.iter().map(|t| t.0));
    out.extend(cx.any_thread_callbacks.iter().map(|c| c.0));
    out.sort_unstable();
    out.dedup();
    out
}

/// Everything below the callbacks of the program's locks and the functions C calls: the bodies `facts`
/// lead to from them, by name or not.
pub(super) fn below_locks(
    cx: &Ctx,
    facts: &FxHashMap<DefId, Facts>,
    dispatch: &locked_props::Dispatch,
    callbacks: &[DefId],
) -> FxHashSet<DefId> {
    let mut todo: Vec<DefId> = callbacks.to_vec();
    todo.extend(called_by_c(cx));
    let mut below = FxHashSet::default();
    while let Some(d) = todo.pop() {
        if !below.insert(d) {
            continue;
        }
        if let Some(f) = facts.get(&d) {
            todo.extend(&f.edges);
            todo.extend(&f.made);
            let slots = f.slots.iter();
            todo.extend(slots.flat_map(|&(i, k)| dispatch.iface_methods(cx, i, k)));
        }
    }
    below
}
