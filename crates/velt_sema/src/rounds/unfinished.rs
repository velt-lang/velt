//! What a check left for another round ([`unfinished`]).

use super::{left_out, never_made_grown, retry_sharing, Assumed};
use crate::body;
use crate::ctx::Ctx;
use crate::view_refusal::ViewsFound;

/// What [`super::run`] would make another round for after the check of `cx`, which has no error and began
/// with `a`, or a warning it would add: a reload from a kept check makes one round alone
/// (`crate::kept_reload`). The questions of [`super::run`]'s loop, each of which also leaves in `cx` what
/// the program is built from ([`Ctx::views_changed`] the views it may make).
pub(crate) fn unfinished(cx: &mut Ctx, a: &mut Assumed) -> Option<&'static str> {
    if cx.literal_views_asked(a) {
        return Some("literals with accessors");
    }
    if cx.views_changed(a) != ViewsFound::Assumed {
        return Some("other views of objects");
    }
    if crate::kept_views::of_nothing(cx) {
        return Some("views of an object the program makes no more");
    }
    if cx.deleted_grown(a) {
        return Some("deleted properties");
    }
    if crate::extra_keys::named::grown(cx, a) {
        return Some("added properties");
    }
    if cx.union_views_grown().is_some() || cx.fn_sites.grown().is_some() {
        return Some("another round");
    }
    if cx.held_borrows && retry_sharing(cx) {
        return Some("the sharing retry");
    }
    if crate::freezable::grown(cx, &mut a.frozen) {
        return Some("freezable types");
    }
    if crate::object_copies::record_views::grown(cx, &mut a.record_views) {
        return Some("record views");
    }
    if left_out::grown(cx, &mut a.left_out) {
        return Some("left out fields");
    }
    if cx.fills_stopped(a) {
        return Some("stopped fills");
    }
    if crate::static_tables::grown(cx, &mut a.static_tables) {
        return Some("static members");
    }
    if never_made_grown(cx, a) {
        return Some("made interfaces");
    }
    if body::literal_unions::grown(cx, &mut a.literal_unions) {
        return Some("returned objects");
    }
    if cx.record_views_late(a) {
        return Some("a view of an object as a record");
    }
    if body::lazy_std::too_late(cx, a) {
        return Some("std it now needs");
    }
    if cx.without_proxy_fields().is_some() || cx.without_any_calls().is_some() {
        return Some("errors to follow no more");
    }
    let warning = cx.missed_by_clause();
    warning.map(|_| "a warning of its rounds")
}
