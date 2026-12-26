//! A round of a check is followed by another when it finds types whose values may be frozen
//! (`crate::freezable`), or the views of objects the program makes (`Ctx::views_changed`), and all
//! that the passes after the inference of what throws report in it is thrown away. Whether it will
//! be is told before those passes: such a round ends with only what the next one is to begin with
//! (`rounds::late_facts`) found.

use rustc_hash::FxHashSet;

use super::{units_reached, Copies, Seen, Write};
use crate::ctx::Ctx;

/// See the module docs.
#[derive(Clone, Default)]
pub(crate) struct Ends {
    /// The check has rounds after this one: a repeated one may end early.
    pub may: bool,
    /// This one did: its errors aren't all known.
    pub ended: bool,
    /// The keys of the freezable types the round started with (`Assumed::frozen`).
    pub known: FxHashSet<String>,
    /// Those told early, until the round's own check of what is frozen has found them.
    pub told: Vec<String>,
}

/// May a round end early? Not with `VELT_ROUNDS_WHOLE=1`, to compare the two.
pub(crate) fn may_end(assumed: &crate::body::lazy_std::Assumed) -> bool {
    !assumed.whole_rounds && std::env::var_os("VELT_ROUNDS_WHOLE").is_none_or(|v| v != "1")
}

/// Is the round repeated for freezable types or views it didn't start with? Told from what the
/// bodies recorded, before the conversions of fresh values are known (`moved_copies`), which take no
/// frozen object away. Not of a round with errors: which steps come after it goes by all of them.
pub(crate) fn told(cx: &mut Ctx) -> bool {
    if !cx.objects.ends.may
        || cx.units_stage == crate::units::Stage::Std
        || crate::error_count(cx) > 0
    {
        return false;
    }
    let freezes = !cx.object_copies.frozen.is_empty() || !cx.objects.frozen_defs.is_empty();
    let views = &cx.object_impls.views;
    let views = views.asked() && !views.expected && !views.refused;
    if !freezes && !views {
        return false;
    }
    let mut c = cx.object_copies.clone();
    units_reached::drop_unreached(cx, &mut c);
    (views && makes_views(cx, &c)) || (freezes && freezes_more(cx, c))
}

/// Does the program make views of objects, of which the round knows none?
fn makes_views(cx: &mut Ctx, c: &Copies) -> bool {
    let before = cx.object_impls.views.clone();
    super::note_uses_of(cx, (&c.writes, &c.record_writes), &c.seen);
    let makes = cx.makes_views();
    cx.object_impls.views = before;
    makes
}

/// Does the program freeze objects of types the round didn't start with?
fn freezes_more(cx: &mut Ctx, c: Copies) -> bool {
    let (views, records) = (&c.view_casts, c.dynamic_records);
    let writes: Vec<Write> = (c.writes.into_iter())
        .filter(|w| !w.view || records)
        .collect();
    let writes = crate::fresh_returns::reaching_writes(cx, writes);
    let mut seen = c.seen;
    seen.extend(
        (c.type_spreads.iter()).map(|&(part, at, into, _)| (part, at, Seen::Spread(Some(into)))),
    );
    // Only what is found counts here: the check at its place reports, and finds it again.
    // It also makes the program's freezable types known (`freezable::finish`), once the ones it
    // finds are: found here, they would hide the rest from it.
    let (before, reported) = (cx.objects.frozen_found.clone(), cx.diags.len());
    let known = (cx.objects.freezable.clone(), cx.counted_objects.clone());
    crate::object_views::check_frozen_dynamic(cx, &seen, &writes, views);
    crate::object_views::check_frozen(cx, &c.frozen, &seen, &writes, &c.defines);
    cx.diags.truncate(reported);
    (cx.objects.freezable, cx.counted_objects) = known;
    let found = std::mem::replace(&mut cx.objects.frozen_found, before);
    let ends = &mut cx.objects.ends;
    ends.told = (found.into_iter())
        .filter(|k| !ends.known.contains(k))
        .collect();
    ends.told.sort();
    !ends.told.is_empty()
}

/// The round ends here, after the check of the copies: with the types told, which are why.
pub(crate) fn end(cx: &mut Ctx) {
    let told = std::mem::take(&mut cx.objects.ends.told);
    let found = &mut cx.objects.frozen_found;
    debug_assert!(
        told.iter().all(|k| found.contains(k)),
        "ICE: a type told freezable early that the round doesn't find: {told:?}"
    );
    found.extend(told);
    cx.objects.ends.ended = true;
    crate::check_work::add_ended_round();
}
