//! A reload whose edit takes out the last conversion to `any` of an object that the program views as another type
//! (`crate::view_refusal`). What the kept check noted of the objects converted (`Ctx::note_dyn_object_source`)
//! stays noted, so the reload would go on making views of a type no `any` holds, where a check of its own makes
//! none.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, ExprKind, TyId, TyKind};
use crate::names_errors::{each_expr, exprs_of};

/// Notes what the bodies of `defs` convert to `any`, before an edit of theirs is checked; nothing where the
/// program makes no views.
pub(crate) fn note(cx: &mut Ctx, defs: &[DefId]) {
    let views = cx.object_impls.views.expected;
    cx.for_reload.converted_before = match views {
        true => converted_in(cx, defs),
        false => FxHashSet::default(),
    };
}

/// The types of the values the bodies of `defs` convert to `any`, and the closures in them.
fn converted_in(cx: &Ctx, defs: &[DefId]) -> FxHashSet<TyId> {
    let (mut out, mut seen) = (FxHashSet::default(), FxHashSet::default());
    let mut todo = defs.to_vec();
    while let Some(d) = todo.pop() {
        if seen.insert(d) {
            exprs_of(cx, d, &mut |_, e| match &e.kind {
                ExprKind::ToDyn { expr, .. } => _ = out.insert(expr.ty),
                ExprKind::Closure(c) => todo.push(*c),
                _ => {}
            });
        }
    }
    out
}

/// Does the program of the reload view objects of a type as another which only the bodies before the edit
/// converted to `any`? Once the views are known (`Ctx::views_changed`).
pub(crate) fn of_nothing(cx: &mut Ctx) -> bool {
    let before = std::mem::take(&mut cx.for_reload.converted_before);
    if before.is_empty() {
        return false;
    }
    let before = held_in(cx, before);
    let viewed = cx.object_impls.views.accepted.iter().map(|(s, _)| *s);
    let left: FxHashSet<TyId> = viewed.filter(|s| before.contains(s)).collect();
    if left.is_empty() {
        return false;
    }
    let mut now = FxHashSet::default();
    each_expr(cx, &mut |_, e| {
        if let ExprKind::ToDyn { expr, .. } = &e.kind {
            now.insert(expr.ty);
        }
    });
    let now = held_in(cx, now);
    !left.is_subset(&now)
}

/// `types` and those of the values in them, as `Ctx::note_dyn_object_source` goes through them.
fn held_in(cx: &mut Ctx, types: FxHashSet<TyId>) -> FxHashSet<TyId> {
    let mut out = FxHashSet::default();
    let mut todo: Vec<TyId> = types.into_iter().collect();
    while let Some(t) = todo.pop() {
        if !out.insert(t) {
            continue;
        }
        if let Some(members) = cx.union_members(t) {
            todo.extend(members);
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, a) if cx.grows_without_end(d, &a) => {}
            TyKind::Adt(d, a) if cx.is_object_type(t) => {
                let fields: Vec<TyId> = (cx.adt(d).into_iter())
                    .flat_map(|x| x.fields.iter().map(|f| f.ty))
                    .collect();
                todo.extend(fields.into_iter().map(|f| cx.subst(f, &a)));
            }
            TyKind::Adt(d, a) if crate::any_iface_sites::std_def(cx, d) => todo.extend(a),
            TyKind::Dyn(i, _) if cx.literal_ifaces.contains(&i) => {
                todo.extend(cx.literal_object(t));
            }
            TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
            TyKind::Tuple(es) => todo.extend(es),
            TyKind::Map(k, v) => todo.extend([k, v]),
            TyKind::FnPtr { ret, .. } => todo.push(ret),
            _ => {}
        }
    }
    out
}
