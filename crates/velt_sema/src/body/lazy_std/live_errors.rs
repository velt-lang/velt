//! May live code print an error? Only then are the hooks checked that print one as Node does
//! (std/lang/hooks/inspect_error.velt, #4598): nearly every program has the class `Error` and its
//! format function, as std throws, and one that prints none is compiled without them.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::hook_index as h;
use velt_common::std_hooks::HookSet;

use super::circular::{held, live_insts};
use super::{mark_hook, note_prints};
use crate::body::lazy_std::{hook_stubs, lowers};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The hooks that print an error, in std/lang/hooks/inspect_error.velt, and the line breaking's
/// `inspectErrorAtom`. Lowering writes one as any
/// other object where they are unchecked (they have a fallback).
pub(super) const ERROR_HOOKS: [usize; 5] = [
    h::inspect_error_head,
    h::inspect_error_atom,
    h::inspect_error_hidden,
    h::inspect_error_has_cause,
    h::inspect_error_cause,
];

/// Those of [`ERROR_HOOKS`] that show a `cause`: only in a program that names one
/// (`names_cause.rs`), as reading one makes std's code for values of any type live.
const CAUSE_HOOKS: [usize; 2] = [h::inspect_error_has_cause, h::inspect_error_cause];

/// What live code prints at the top level.
#[derive(Clone, Default)]
pub(in crate::body::lazy_std) struct ErrorPrints {
    /// The types printed, each with whether an error itself is written another way there: as text
    /// (`String(e)`), or thrown and not caught (`uncaughtHeader`). What it holds is printed.
    pub(in super::super) types: FxHashSet<(TyId, bool)>,
    /// What there was to look at when [`demand`] last looked.
    pub(in super::super) asked: (usize, usize, usize, usize),
    /// A value printed may hold an error.
    pub(in super::super) found: bool,
    /// The hooks marked, or left to the next round (`Assumed::hooks`) as they were needed only once
    /// no std module can be added: a bit each, in the order of [`ERROR_HOOKS`].
    pub(in super::super) asked_for: u32,
    /// Does the program name a `cause` (`names_cause.rs`), once looked: its text doesn't change.
    pub(in super::super) cause: Option<bool>,
}

impl ErrorPrints {
    /// Live code prints a value of type `t`; `other`: not an error itself ([`Self::types`]).
    pub(super) fn note(&mut self, t: TyId, other: bool) {
        if !self.found {
            self.types.insert((t, other));
        }
    }
}

/// Live code throws values of the types `thrown`: one that isn't caught is printed.
pub(in crate::body::lazy_std) fn note_thrown(cx: &mut Ctx, thrown: &[TyId]) {
    note_prints(cx, thrown.iter().map(|&t| (t, false)), true);
}

/// Marks the hooks that print an error, once a value printed may hold one, of those `demanded` by
/// the constructs. Whether any was newly marked.
pub(super) fn demand(cx: &mut Ctx, demanded: &HookSet) -> bool {
    // A check nothing lowers has no use for them, nor for what a further round would find.
    if !demanded.contains(h::inspect_error_head) || !lowers(cx) {
        return false;
    }
    if cx.units_walk.settled.no_error {
        return false;
    }
    let assumed = |cx: &Ctx, i| cx.lazy.stubs.assumed(i);
    if !cx.lazy.live.error_prints.found {
        let live = &cx.lazy.live;
        let now = (
            // (Whether the program holds a promise is known only as its code is walked.)
            live.error_prints.types.len() * 2 + usize::from(live.promises),
            cx.lazy.dyn_held.len() + live.held.targs.len(),
            live.adts.len(),
            cx.impls.len(),
        );
        let known = assumed(cx, h::inspect_error_head);
        if !known && live.error_prints.asked == now {
            return false;
        }
        cx.lazy.live.error_prints.asked = now;
        if !known && !may_print_error(cx) {
            return false;
        }
        cx.lazy.live.error_prints.found = true;
    }
    let cause = match cx.lazy.live.error_prints.cause {
        Some(c) => c,
        None => crate::names_cause::names_cause(cx, 0),
    };
    cx.lazy.live.error_prints.cause = Some(cause);
    let mut marked = false;
    for (n, i) in ERROR_HOOKS.into_iter().enumerate() {
        let bit = 1 << n;
        let wanted = demanded.contains(i) && (cause || !CAUSE_HOOKS.contains(&i));
        if !wanted || cx.lazy.live.error_prints.asked_for & bit != 0 {
            continue;
        }
        cx.lazy.live.error_prints.asked_for |= bit;
        if cx.lazy.live.finishing {
            if !assumed(cx, i) {
                cx.lazy.live.late.hooks.push(i);
            }
            continue;
        }
        // A prebuilt one is declared where the build links its object (`demand_gated`).
        let hook = &velt_common::std_hooks::HOOKS[i];
        if !hook_stubs::declared_lowered(cx, hook) {
            marked |= mark_hook(cx, i);
        }
    }
    marked
}

/// May a value live code prints at the top level ([`ErrorPrints::types`]) be an error that is
/// printed there, or hold one? A walk over what printing shows of each ([`held`]), to the first
/// class that extends `Error`. A type parameter's values are of any live type argument.
fn may_print_error(cx: &mut Ctx) -> bool {
    let Some(error) = cx.prelude_adt("Error") else {
        return false;
    };
    let live: Vec<TyId> = cx.lazy.live.types.iter().copied().collect();
    let insts = live_insts(cx, &live);
    let mut todo: Vec<(TyId, bool)> = cx.lazy.live.error_prints.types.iter().copied().collect();
    let mut seen: FxHashSet<(TyId, bool)> = FxHashSet::default();
    while let Some((t, other)) = todo.pop() {
        if !seen.insert((t, other)) {
            continue;
        }
        let kind = cx.ty.kind(t).clone();
        if matches!(kind, TyKind::Param(_) | TyKind::Op(..)) {
            todo.extend(cx.lazy.live.held.targs.iter().map(|&t| (t, other)));
            continue;
        }
        // A type whose fields never end: the program is rejected (`crate::expansive_types`).
        if matches!(&kind, TyKind::Adt(d, a) if cx.cut_growing(*d, a)) {
            continue;
        }
        // Printed as `Promise { <rejected> reason }`: one of std's own doesn't get into what a program
        // prints that holds none itself.
        if matches!(kind, TyKind::Promise(..)) && !cx.lazy.live.promises {
            continue;
        }
        let is_error = match &kind {
            TyKind::Adt(d, _) => extends(cx, *d, error),
            _ => false,
        };
        match (is_error, other) {
            (true, false) => return true,
            // Its text or its header alone.
            (true, true) => continue,
            (false, _) => {}
        }
        // The value itself, seen as another type: its members', what an `any` holds.
        let same = other
            && match &kind {
                TyKind::Option(..) | TyKind::Shared(_) | TyKind::Dyn(..) => true,
                _ => cx.union_members(t).is_some(),
            };
        let Some(parts) = held(cx, t, &insts) else {
            return true;
        };
        todo.extend(parts.into_iter().map(|p| (p, same)));
    }
    false
}

/// Is class `d` the class `base`, or does it extend it?
fn extends(cx: &Ctx, mut d: DefId, base: DefId) -> bool {
    // As many steps as a chain of classes may have; a cycle is reported elsewhere.
    for _ in 0..256 {
        if d == base {
            return true;
        }
        let Some(TyKind::Adt(b, _)) = cx.adt(d).and_then(|a| a.base).map(|b| cx.ty.kind(b)) else {
            return false;
        };
        d = *b;
    }
    false
}
