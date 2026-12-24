//! A closure capture that shares a `Mutex` or an `RwLock` held by value (`hir::Capture::share`:
//! the variable is used after the closure is made, in an async function; a sync function's
//! closure borrows it) would give the closure a second lock with its own value. Lowering refuses every such share it makes (velt_vir `boxing` `close_share`,
//! "this shares a `Mutex` held by value"), but only while building: `velt check` accepted these
//! programs (#4882). This pass reports the capture shares lowering would report, with the same
//! words, so a check finds them too.
//!
//! It reports no program a build accepts: only captures of a lock itself (a lock in an object
//! that is shared is the object's), and only in code the build lowers. Reachability is followed
//! from the entry through direct calls, function references, closures and globals' initializers
//! only; a closure reached otherwise (through a virtual or interface call, a constructor) is left
//! to the build, as are the shares only lowering makes (a copy for generic code, a borrow through
//! a counted container).

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};

pub(crate) fn check(cx: &mut Ctx, entry: Option<DefId>) {
    let Some(entry) = entry else {
        return;
    };
    let locks: Vec<DefId> = [cx.mutex_ty(), cx.rwlock_ty()]
        .into_iter()
        .flatten()
        .collect();
    // A unit's functions not read yet are as its own check left them, which noted whether any
    // shares a lock (`units::Summaries::shares_lock`): the look decodes none of them.
    let shared = cx.unit_sums.shares_lock || any_shares(cx, &locks);
    if locks.is_empty() || !shared {
        return;
    }
    let mut found: Vec<(Span, TyId)> = vec![];
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut work = vec![entry];
    while let Some(d) = work.pop() {
        if !seen.insert(d) {
            continue;
        }
        match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => {
                for c in f.captures.iter().filter(|c| c.share) {
                    let t = f.body.locals[c.inner.0 as usize].ty;
                    if is_lock(cx, t, &locks) {
                        let at = cx.try_fn(d).map_or(Span::DUMMY, |fi| fi.span);
                        found.push((at, t));
                    }
                }
                crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| reached(e, &mut work));
            }
            Some(Def::Global(g)) => {
                crate::visit_ref::exprs_in(&g.init, &mut |e: &Expr| reached(e, &mut work));
            }
            // A module-level constant's definition is built after the checks
            // (`finalize::build_defs`): its initializer is still its `DefInfo`'s, a closure the
            // constant holds included (`const work = async () => { … }`).
            None => {
                if let DefInfo::Global(g) = &cx.info[d.0 as usize] {
                    if let Some(init) = &g.init {
                        crate::visit_ref::exprs_in(init, &mut |e: &Expr| reached(e, &mut work));
                    }
                }
            }
            _ => {}
        }
    }
    found.sort_by_key(|(s, _)| (s.file, s.lo, s.hi));
    found.dedup_by_key(|(s, _)| *s);
    for (at, t) in found {
        let n = cx.display(t);
        let n = n.split('<').next().unwrap_or(&n).to_string();
        cx.error(
            Diagnostic::error(
                format!("this shares a `{n}` held by value, which would make it a second lock"),
                at,
            )
            .with_note(format!(
                "use the variable holding it in place, or share the lock itself: `shared(new {n}(…))`"
            )),
        );
    }
}

/// The definitions expression `e` makes reachable.
fn reached(e: &Expr, work: &mut Vec<DefId>) {
    match &e.kind {
        E::Call {
            callee: Callee::Def(d, _),
            ..
        }
        | E::FnRef(d, _)
        | E::Closure(d)
        | E::Global(d) => work.push(*d),
        _ => {}
    }
}

/// Is `t` the prelude's `Mutex` or `RwLock` itself?
fn is_lock(cx: &Ctx, t: TyId, locks: &[DefId]) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if locks.contains(d))
}

/// Does any function of std's unit, just checked, share a lock in a capture
/// (`units::Summaries::shares_lock`)?
pub(crate) fn in_unit(cx: &mut Ctx) -> bool {
    let locks: Vec<DefId> = [cx.mutex_ty(), cx.rwlock_ty()]
        .into_iter()
        .flatten()
        .collect();
    any_shares(cx, &locks)
}

/// Does any definition read so far share a lock in a capture?
fn any_shares(cx: &Ctx, locks: &[DefId]) -> bool {
    (cx.defs.iter_read()).any(|(_, d)| shares_lock(cx, d.as_ref(), locks))
}

/// Does `d` share a lock in a capture (a quick look before the walk)?
fn shares_lock(cx: &Ctx, d: Option<&Def>, locks: &[DefId]) -> bool {
    match d {
        Some(Def::Fn(f)) => (f.captures.iter())
            .filter(|c| c.share)
            .any(|c| is_lock(cx, f.body.locals[c.inner.0 as usize].ty, locks)),
        _ => false,
    }
}
