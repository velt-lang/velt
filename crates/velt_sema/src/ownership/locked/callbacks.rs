//! Which closures `with` calls (super module docs): the closures the argument may be
//! (`super::values`: a literal, a local bound only to closure literals, a conditional, a
//! captured variable, what a function returns: `m.with(makeCb(out))`), and, through a
//! function parameter that reaches `with`, the closures passed for it (to a fixpoint). Any other function value is *opaque*: its body is
//! not visible, so its type and the functions it may be are checked (`super::opaque`).

use rustc_hash::FxHashSet;

use super::values::Resolver;
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId};
use crate::visit_ref;

#[derive(Default)]
pub(super) struct Found {
    /// Closures `with` calls, and whether the literal is `with`'s argument itself.
    pub(super) callbacks: Vec<(DefId, bool)>,
    /// The literals written as the argument of a `Mutex`'s `with` (not an `RwLock`'s
    /// `read` or `write`): only those take variables along into the lock (`super::moves`).
    pub(super) mutex_literals: FxHashSet<DefId>,
    /// The literals written as the argument of an `RwLock`'s `write`: they take along the
    /// resources they store into the value, as a `Mutex`'s do (`super::resources`), and nothing
    /// else.
    pub(super) write_literals: FxHashSet<DefId>,
    /// Named functions `with` calls, and where they are passed.
    pub(super) named: Vec<(DefId, velt_common::Span)>,
    /// Opaque callbacks: the function passing them, and the argument expressions.
    pub(super) opaque: Vec<(DefId, Expr)>,
    /// `(function, parameter index)` of parameters passed to `with` as the callback.
    params: FxHashSet<(DefId, usize)>,
    /// The closures written as (or resolved from) the argument of an `RwLock`'s `read`, and
    /// the function each `read` call is in.
    pub(super) reads: Vec<(DefId, DefId)>,
}

impl Found {
    /// Notes the callbacks for a reload that keeps the lock checks (`crate::kept_checks`).
    pub(super) fn keep(&self, cx: &mut Ctx, res: &Resolver) {
        if !cx.rules.keeps_checks() {
            return;
        }
        let named = self.named.iter().map(|n| n.0);
        let run = self.callbacks.iter().map(|c| c.0).chain(named).collect();
        let unknown = !self.opaque.is_empty();
        let noted = crate::kept_checks::Callbacks::of(cx, run, &res.looked, unknown);
        cx.rules.note_callbacks(noted);
    }
}

/// Every callback of the program's `with` calls.
pub(super) fn find(cx: &mut Ctx, res: &mut Resolver) -> Found {
    let fns: Vec<DefId> = cx.unit_fns();
    let mut found = Found::default();
    // The functions each function calls, noted on the first walk: a function calling none of
    // those with a parameter that reaches `with` has no argument to resolve, and is not walked
    // again for each round of the fixpoint below.
    let mut callees: Vec<FxHashSet<DefId>> = Vec::with_capacity(fns.len());
    for &d in &fns {
        let mut called = FxHashSet::default();
        let calls = calls_in(
            cx,
            d,
            |c, _| {
                matches!(
                    c,
                    Callee::Intrinsic(Intrinsic::MutexWith | Intrinsic::LockRead)
                )
            },
            Some(&mut called),
        );
        callees.push(called);
        for (args, params, read) in calls {
            if let [m, cb] = args.as_slice() {
                if let E::Closure(c) = &cb.kind {
                    match (cx.is_rwlock(m.ty), read) {
                        (false, _) => found.mutex_literals.insert(*c),
                        (true, false) => found.write_literals.insert(*c),
                        (true, true) => false,
                    };
                }
                let before = found.callbacks.len();
                resolve(cx, res, d, cb, &params, true, &mut found);
                if read {
                    let new = found.callbacks[before..].iter().map(|c| (c.0, d));
                    let new: Vec<(DefId, DefId)> = new.collect();
                    found.reads.extend(new);
                }
            }
        }
    }
    loop {
        let before = found.params.len();
        for (k, &d) in fns.iter().enumerate() {
            if !found.params.iter().any(|(g, _)| callees[k].contains(g)) {
                continue;
            }
            let locked = found.params.clone();
            let calls = calls_in(
                cx,
                d,
                |c, i| matches!(c, Callee::Def(g, _) if locked.contains(&(*g, i))),
                None,
            );
            for (args, params, _) in calls {
                for a in args {
                    resolve(cx, res, d, &a, &params, false, &mut found);
                }
            }
        }
        if found.params.len() == before {
            return found;
        }
    }
}

/// A callback argument of a call in function `d`.
fn resolve(
    cx: &mut Ctx,
    res: &mut Resolver,
    d: DefId,
    cb: &Expr,
    params: &[LocalId],
    at_with: bool,
    found: &mut Found,
) {
    let direct = at_with && matches!(cb.kind, E::Closure(_));
    if let E::Local(l, _) = cb.kind {
        let closure = cx.fn_info(d).kind == FnKind::Closure;
        if let (Some(i), false) = (params.iter().position(|p| *p == l), closure) {
            found.params.insert((d, i));
            return;
        }
    }
    match res.expr(cx, d, cb) {
        Some(cs) => {
            for c in cs {
                match cx.fn_info(c).kind {
                    FnKind::Closure => found.callbacks.push((c, direct)),
                    _ => found.named.push((c, cb.span)),
                }
            }
        }
        None => found.opaque.push((d, cb.clone())),
    }
}

/// The arguments of the calls in function `d` that `pick(callee, argument index)` selects
/// (all of a call's arguments when any is selected), with `d`'s parameters.
/// The flag is set for an `RwLock`'s `read` call. With `called`, the functions `d` calls are
/// added to it.
type Calls = Vec<(Vec<Expr>, Vec<LocalId>, bool)>;

fn calls_in(
    cx: &mut Ctx,
    d: DefId,
    pick: impl Fn(&Callee, usize) -> bool,
    mut called: Option<&mut FxHashSet<DefId>>,
) -> Calls {
    let Some(f) = cx.defs.lend(d) else {
        return vec![];
    };
    let mut args_found: Vec<(Vec<Expr>, bool)> = vec![];
    visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
        if let E::Call { callee, args } = &e.kind {
            if let (Callee::Def(g, _), Some(called)) = (callee, called.as_deref_mut()) {
                called.insert(*g);
            }
            let picked: Vec<Expr> = (0..args.len())
                .filter(|i| pick(callee, *i))
                .map(|i| args[i].clone())
                .collect();
            if matches!(
                callee,
                Callee::Intrinsic(Intrinsic::MutexWith | Intrinsic::LockRead)
            ) && !picked.is_empty()
            {
                let read = matches!(callee, Callee::Intrinsic(Intrinsic::LockRead));
                args_found.push((args.clone(), read));
            } else if !picked.is_empty() {
                args_found.push((picked, false));
            }
        }
    });
    let params: Vec<LocalId> = f.params.iter().map(|p| p.local).collect();
    cx.defs.give(d, f);
    args_found
        .into_iter()
        .map(|(a, read)| (a, params.clone(), read))
        .collect()
}
