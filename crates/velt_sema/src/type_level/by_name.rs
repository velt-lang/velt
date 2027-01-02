//! The deferred types of the methods a dynamic value runs by name ([`crate::named_calls`], #943):
//! what those [`super::instances`] found the methods to need is reduced at each class type's
//! arguments.
//!
//! Nothing here is an error: where something a method needs can't be evaluated, all it asked for
//! is forgotten, and lowering says so if the program's code has that method after all.

use rustc_hash::FxHashSet;

use super::instances::{at, ops_in, Needs};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};
use crate::inst_sites::{carry_guard, Uses};
use crate::named_calls::NamedCalls;
use crate::types::collect_params;

/// Reduces what the methods run by name need (module docs). `needs`: the deferred types of each
/// unit of `uses`.
pub(super) fn reach(cx: &mut Ctx, uses: &[(DefId, Uses)], needs: &Needs) {
    let Some(calls) = NamedCalls::of(cx, uses, needs.keys().copied().collect()) else {
        return;
    };
    cx.reduce_or_forget(|cx| {
        let mut failed: Vec<TyId> = vec![];
        calls.each(cx, |cx, m, args| method(cx, needs, m, args, &mut failed));
        failed
    });
}

/// Reduces what method `m` needs at `args`, and what the types those become hold; all it asked for
/// into `failed` where one of them can't be evaluated.
fn method(cx: &mut Ctx, needs: &Needs, m: DefId, args: &[TyId], failed: &mut Vec<TyId>) {
    let mut asked: FxHashSet<TyId> = FxHashSet::default();
    let mut walked = FxHashSet::default();
    let mut work: Vec<TyId> = vec![];
    for (k, guard, _) in needs.get(&m).into_iter().flatten() {
        let mut ps = vec![];
        collect_params(&cx.ty, *k, &mut ps);
        // (A type parameter of its own: only a generic call says what it is.)
        let known = ps.iter().all(|p| (*p as usize) < args.len());
        if known && carry_guard(cx, *guard, args, 0).is_some() {
            work.push(at(cx, *k, args));
        }
    }
    let mut fails = false;
    while let Some(k) = work.pop() {
        if !asked.insert(k) {
            continue;
        }
        let Some(r) = cx.reduces(k) else {
            fails = true;
            continue;
        };
        ops_in(cx, r, &mut walked, &mut work);
    }
    if fails {
        failed.extend(asked);
    }
}
