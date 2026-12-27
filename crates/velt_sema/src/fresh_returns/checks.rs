//! The widened call results (`super::FreshCheck`), checked once every body is.

use super::{fresh_functions, report, FreshCheck};
use crate::ctx::Ctx;
use crate::ownership::by_program::std_wrote;
use crate::units::Stage;

/// Report the widened call results whose callees may return a value something else references.
pub(crate) fn check(cx: &mut Ctx) {
    let mut checks = std::mem::take(&mut cx.fresh_checks);
    checks.append(&mut cx.object_impls.fresh_checks);
    if cx.units_stage != Stage::Std {
        return kept(cx, checks);
    }
    let (of_std, others): (Vec<_>, Vec<_>) =
        checks.into_iter().partition(|c| std_wrote(cx, c.span));
    kept(cx, of_std);
    // A package's code checked with std is judged as in a whole check where no class overrides what it
    // calls (`std_wrote`).
    let stage = std::mem::replace(&mut cx.units_stage, Stage::Both);
    kept(cx, others);
    cx.units_stage = stage;
}

fn kept(cx: &mut Ctx, checks: Vec<FreshCheck>) {
    if checks.is_empty() {
        return;
    }
    let fresh = fresh_functions(cx, checks.iter().flat_map(|c| c.callees.iter().copied()));
    for c in checks {
        if let Some(d) = c.callees.iter().find(|d| !fresh.contains(d)) {
            report(cx, *d, &c);
        }
    }
}
