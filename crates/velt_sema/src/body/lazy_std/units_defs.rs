//! Which definitions of std's unit a pass over every definition reads, in the app's stage of a
//! check by units (#2943): std's unit holds every std module, and reading one of its definitions
//! decodes it. A pass whose answer depends on the std code a program has reads what the units
//! walk reached ([`walked`], [`super::walks`]); one over every definition of a kind reads those of
//! the modules lazy std would have loaded, told by the unit's summary without reading the others
//! ([`defs_of`], `units::Summaries::places`).

use crate::ctx::Ctx;
use crate::hir::DefId;

/// The definitions below `n` an analysis whose answer depends on the std code a program has
/// reads ([`super::walks`]), for a loop over every definition that asks before it reads one:
/// reading a definition of std's unit decodes it. A list, so the loop may write `cx`.
pub(crate) fn walked(cx: &Ctx, n: usize) -> Vec<usize> {
    (0..n)
        .filter(|&i| super::walks(cx, DefId(i as u32)))
        .collect()
}

/// Is definition `d` one the program has: in the app's stage of a check by units, one of a
/// module lazy std would have loaded ([`defs_of`]), told by the unit's summary without reading
/// it; otherwise every definition.
pub(crate) fn exists(cx: &Ctx, d: DefId) -> bool {
    if cx.units_stage != crate::units::Stage::App
        || d.0 >= cx.unit_base
        || cx.lazy.units_live_memo.is_none()
    {
        return true;
    }
    match cx.unit_sums.places.get(d.0 as usize) {
        Some(&(_, m)) if m != crate::units::NO_MODULE => {
            (cx.lazy.units_loaded_memo.get(m as usize).copied()).unwrap_or(true)
        }
        _ => true,
    }
}

/// The definitions of kind `kind` (`units::kind`) a pass over every definition of that kind
/// reads, in definition order. In the app's stage of a check by units: std's of the modules lazy
/// std would have loaded for the program (found by `prepare_walk`; every one before it), by the
/// unit's summary, then the app's. Otherwise every definition of that kind.
pub(crate) fn defs_of(cx: &Ctx, kind: u8) -> Vec<usize> {
    let loaded = &cx.lazy.units_loaded_memo;
    let walked = cx.lazy.units_live_memo.is_some();
    defs_of_modules(cx, kind, &|m| {
        !walked || loaded.get(m).copied().unwrap_or(true)
    })
}

/// [`defs_of`] with the modules of std's unit whose definitions are read given by `keep` (by
/// module index; a definition that keeps no module is always read).
pub(crate) fn defs_of_modules(cx: &Ctx, kind: u8, keep: &dyn Fn(usize) -> bool) -> Vec<usize> {
    let of_kind = |i: usize| crate::units::place(&cx.info[i]).0 == kind;
    if cx.units_stage != crate::units::Stage::App {
        return (0..cx.info.len()).filter(|&i| of_kind(i)).collect();
    }
    let base = cx.unit_base as usize;
    let places = &cx.unit_sums.places;
    let mut out: Vec<usize> = (0..base.min(places.len()))
        .filter(|&i| {
            let (k, m) = places[i];
            k == kind && (m == crate::units::NO_MODULE || keep(m as usize))
        })
        .collect();
    // A unit without places (none should be): read its definitions.
    out.extend((places.len()..base).filter(|&i| of_kind(i)));
    out.extend((base..cx.info.len()).filter(|&i| of_kind(i)));
    out
}
