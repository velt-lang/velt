//! Which functions' summaries ([`super::summary`]) the `with` checks of a program read.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, ExprKind as E, FnDef};

/// The functions whose summaries the checks of `found`'s callbacks may read: those called by
/// name in the bodies `take_bodies` gathers (the callback and closures, which a function value
/// may resolve to wherever they are made) and the named functions those values resolve to
/// (each named somewhere as a value, `ExprKind::FnRef`). Not the candidates of an opaque callback
/// (`candidates.rs`): every named function with the callback's parameter types, even one only
/// ever called directly, so a program with one summarizes every function (`check_locked`).
pub(super) fn asked(cx: &Ctx, found: &super::callbacks::Found) -> FxHashSet<DefId> {
    // Each callback is also a closure or a function named as a value, found below; these two
    // only keep the set right should that stop holding.
    let mut out: FxHashSet<DefId> = found.callbacks.iter().map(|c| c.0).collect();
    out.extend(found.named.iter().map(|n| n.0));
    for d in super::dispatch::program_fns(cx) {
        let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            continue;
        };
        if cx.fn_info(d).kind == crate::defs::FnKind::Closure {
            out.insert(d);
        }
        match super::of_unit::named(cx, d) {
            Some(names) => out.extend(names),
            None => out.extend(named_in(f)),
        }
    }
    out
}

/// The functions body `f` names as values.
pub(super) fn named_in(f: &FnDef) -> Vec<DefId> {
    let mut out = vec![];
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        if let E::FnRef(g, _) = &e.kind {
            out.push(*g);
        }
    });
    out
}
