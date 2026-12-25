//! Does a unit with the program's packages in it fit the program? Its bodies were checked before
//! there was a program, with the answers that held then: no value is a proxy, no type is frozen, a
//! function type written without `throws` throws nothing. A program that changes one is checked again over std's unit alone,
//! its packages with it (`at::check_again`), so that no answer is used that isn't the program's.
//!
//! Std's bodies are asked again one by one instead (`units::glue`, `units::raised`,
//! `units::std_calls`), and the packages' with them for the methods a program overrides or
//! implements; for the rest packages take this coarse rule until they are too (#7066 part B).

use super::Stage;
use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;

/// What of the program (or, in the unit's own stage, of the packages) the unit's bodies don't
/// know, the first there is, after the rounds that ended in `cx` with `assumed`.
pub(crate) fn unknown_to_packages(cx: &Ctx, assumed: &Assumed) -> Option<&'static str> {
    // What the rounds found that bodies are checked otherwise for: the next stage and the program
    // that takes the unit from disk begin without it.
    let found = assumed
        .changes_bodies()
        .or_else(|| cx.fn_sites.seeds.changes_bodies())
        .or_else(|| (!cx.union_views.assumed.is_empty()).then_some("sees unions as others"));
    if found.is_some() || cx.units_stage != Stage::App {
        return found;
    }
    cx.loads_adt("Proxy").then_some("makes proxies")
}
