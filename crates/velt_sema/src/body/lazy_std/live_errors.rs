//! May live code print an error? Only then are the hooks checked that print one as Node does
//! (std/lang/hooks/inspect_error.velt, #4598): nearly every program has the class `Error` and its
//! format function, as std throws, and one that prints none is compiled without them.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::hook_index as h;
use velt_common::std_hooks::HookSet;

use super::{held, live_insts, mark_hook};
use crate::body::lazy_std::hook_stubs;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The hooks that print an error, in std/lang/hooks/inspect_error.velt, and the line breaking's
/// `inspectErrorAtom`. Lowering writes one as any
/// other object where they are unchecked (they have a fallback).
pub(super) const ERROR_HOOKS: [usize; 6] = [
    h::inspect_error_head,
    h::inspect_error_atom,
    h::inspect_error_hidden,
    h::inspect_error_extras,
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
    /// Found only once no std module can be added: left to the next round (`Assumed::hooks`).
    pub(in super::super) late: bool,
}

impl ErrorPrints {
    /// Live code prints a value of type `t`; `other`: not an error itself ([`Self::types`]).
    pub(super) fn note(&mut self, t: TyId, other: bool) {
        if !self.found {
            self.types.insert((t, other));
        }
    }
}

/// Marks the hooks that print an error, once a value printed may hold one, of those `demanded` by
/// the constructs. Whether any was newly marked.
pub(super) fn demand(cx: &mut Ctx, demanded: &HookSet) -> bool {
    if !demanded.contains(h::inspect_error_head) {
        return false;
    }
    if !cx.lazy.live.error_prints.found {
        let live = &cx.lazy.live;
        let now = (
            live.error_prints.types.len(),
            cx.lazy.dyn_held.len() + live.held.targs.len(),
            live.adts.len(),
            cx.impls.len(),
        );
        let assumed = cx.lazy.stubs.assumed(h::inspect_error_head);
        if !assumed && live.error_prints.asked == now {
            return false;
        }
        cx.lazy.live.error_prints.asked = now;
        if !assumed && !may_print_error(cx) {
            return false;
        }
        cx.lazy.live.error_prints.found = true;
    }
    let cause = crate::names_cause::names_cause(cx);
    let hooks = (ERROR_HOOKS.into_iter())
        .filter(|&i| demanded.contains(i) && (cause || !CAUSE_HOOKS.contains(&i)));
    if cx.lazy.live.finishing {
        if !cx.lazy.stubs.assumed(h::inspect_error_head) && !cx.lazy.live.error_prints.late {
            cx.lazy.live.error_prints.late = true;
            cx.lazy.live.late.hooks.extend(hooks);
        }
        return false;
    }
    let mut marked = false;
    for i in hooks {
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
