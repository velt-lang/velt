//! A reload whose edit takes out the last object of a type that the program views as another
//! (`crate::view_refusal`). What the kept check noted of the objects converted stays noted, so the reload would
//! go on making views of a type nothing is of, where a check of its own makes none.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, ExprKind, TyId};
use crate::names_errors::{each_expr, exprs_of};

/// Notes the types of the objects the bodies of `defs` make, before an edit of theirs is checked; none where the
/// program makes no views.
pub(crate) fn note(cx: &mut Ctx, defs: &[DefId]) {
    let views = cx.object_impls.views.expected;
    cx.for_reload.made_before = match views {
        true => made_in(cx, defs),
        false => FxHashSet::default(),
    };
}

/// The types of the objects the bodies of `defs` make, and the closures in them.
fn made_in(cx: &Ctx, defs: &[DefId]) -> FxHashSet<TyId> {
    let (mut out, mut seen) = (FxHashSet::default(), FxHashSet::default());
    let mut todo = defs.to_vec();
    while let Some(d) = todo.pop() {
        if seen.insert(d) {
            exprs_of(cx, d, &mut |_, e| match &e.kind {
                ExprKind::AdtLit { .. } => _ = out.insert(e.ty),
                ExprKind::Closure(c) => todo.push(*c),
                _ => {}
            });
        }
    }
    out
}

/// Does the program of the reload view objects of a type as another which only the bodies made before the edit?
/// Once the views are known (`Ctx::views_changed`).
pub(crate) fn of_nothing(cx: &Ctx) -> bool {
    let viewed = cx.object_impls.views.accepted.iter().map(|(s, _)| *s);
    let mut left: FxHashSet<TyId> = viewed
        .filter(|s| cx.for_reload.made_before.contains(s))
        .collect();
    if !left.is_empty() {
        each_expr(cx, &mut |_, e| {
            if matches!(e.kind, ExprKind::AdtLit { .. }) {
                left.remove(&e.ty);
            }
        });
    }
    !left.is_empty()
}
