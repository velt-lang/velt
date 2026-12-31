//! What the program does with the values it converts, for the views (`Ctx::views_changed`): which
//! writes, looks and records there are decides which objects may be views.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{units_reached, Seen, Write};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// [`super::check`]'s first step, before anything is taken: for views decided once the bodies are checked
/// (`view_refusal/early.rs`).
pub(crate) fn note_view_uses(cx: &mut Ctx) {
    let mut c = cx.object_copies.clone();
    units_reached::drop_unreached(cx, &mut c);
    note_uses_of(
        cx,
        (&c.writes, &c.record_writes),
        &c.seen,
        c.dynamic_records,
    );
}

/// [`note_view_uses`] before std is walked: what the program's own code does.
pub(crate) fn note_own_view_uses(cx: &mut Ctx) {
    let std: FxHashSet<_> = (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect();
    let c = &cx.object_copies;
    let (mut writes, mut records) = (c.writes.clone(), c.record_writes.clone());
    let (seen, dynamic_records) = (c.seen.clone(), c.dynamic_records);
    writes.retain(|w| !std.contains(&w.span.file));
    records.retain(|w| !std.contains(&w.1.file));
    note_uses_of(cx, (&writes, &records), &seen, dynamic_records);
}

/// Which writes and looks there are decides which objects may be views (`Ctx::views_changed`).
pub(super) fn note_uses_of(
    cx: &mut Ctx,
    (writes, record_writes): (&[Write], &[(TyId, Span)]),
    seen: &[(TyId, Span, Seen)],
    dynamic_records: bool,
) {
    let views = &cx.object_impls.views;
    if views.asked() || !views.generator_holders.is_empty() {
        let std: FxHashSet<_> = (cx.modules.iter().filter(|m| m.is_std))
            .map(|m| m.file)
            .collect();
        cx.object_impls.views.writes = (writes.iter())
            .filter(|w| !std.contains(&w.span.file))
            .map(|w| (w.ty, w.name.clone(), w.dynamic || w.view))
            .collect();
        cx.object_impls.views.any_writes = (writes.iter())
            .filter(|w| w.dynamic && !w.view && !std.contains(&w.span.file))
            .map(|w| w.name.clone())
            .collect();
        cx.object_impls.views.adding_writes = (writes.iter())
            .filter(|w| (w.view && dynamic_records) || (w.dynamic && !w.view))
            .filter(|w| !std.contains(&w.span.file))
            .map(|w| w.name.clone())
            .collect();
        if !cx.object_impls.views.given.is_empty() {
            let dynamic: Vec<&Write> = (writes.iter())
                .filter(|w| (w.dynamic || w.view) && !std.contains(&w.span.file))
                .collect();
            if !dynamic.is_empty() {
                cx.object_impls.views.added_keys =
                    crate::element_flow::added_keys(cx, &dynamic, dynamic_records);
            }
        }
        cx.note_looked(seen);
        cx.note_written_records(record_writes, writes);
        cx.note_uncopied();
        // The rows of the lists generic code casts to (`cast<Row[]>`) are elements too.
        if !writes.is_empty() {
            cx.instantiated_view_targets();
        }
        if !cx.object_impls.views.elements.is_empty()
            || !crate::element_flow::rows_targets(cx).is_empty()
        {
            cx.object_impls.views.element_writes = crate::element_flow::element_writes(cx, writes);
        }
    }
}
