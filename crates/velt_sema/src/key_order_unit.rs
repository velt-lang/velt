//! What std's unit keeps of its bodies for [`super::observed`], so that a check by units doesn't read
//! them, which decodes each one the program has: those that observe a value, or that hand a type of
//! theirs to a function of the unit that does. Which of the unit's functions observe a type
//! parameter is the same in every program, so the other calls add nothing and are left out. With
//! `VELT_UNITS_KEPT_CHECK=1` a check reads the bodies too and compares.

use super::{bodies_of, params_of, Bodies, Body, Observed};
use crate::body::lazy_std;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};
use crate::units::Stage;

/// What a finished unit keeps (`units::Summaries`).
#[derive(Clone, Default)]
pub(crate) struct Kept {
    /// The bodies that add something, in definition order.
    bodies: Vec<(DefId, Body)>,
    /// The definitions with a type parameter whose values they observe, sorted.
    observing: Vec<DefId>,
}

/// As std's stage ends: what the app's stage asks of its bodies.
pub(crate) fn keep(cx: &Ctx) -> Kept {
    let mut bodies = bodies_of(cx, &|_| true);
    let (params, _) = params_of(cx, &bodies);
    let mut observing: Vec<DefId> = (params.iter())
        .filter(|(_, ps)| !ps.is_empty())
        .map(|(&d, _)| d)
        .collect();
    observing.sort_unstable();
    let observes = |d: &DefId| observing.binary_search(d).is_ok();
    for b in bodies.values_mut() {
        b.calls.retain(|(g, _)| observes(g));
        b.closures.retain(observes);
    }
    bodies.retain(|_, b| {
        !(b.calls.is_empty() && b.closures.is_empty() && b.looks.is_empty() && b.direct.is_empty())
    });
    let mut bodies: Vec<(DefId, Body)> = bodies.into_iter().collect();
    bodies.sort_unstable_by_key(|(d, _)| *d);
    Kept { bodies, observing }
}

/// [`super::observed`], with what the unit keeps of its bodies.
pub(super) fn compute(cx: &mut Ctx, instances: &[(DefId, Vec<TyId>)]) -> Observed {
    lazy_std::prepare_walk(cx);
    let Some(bodies) = with_kept(cx) else {
        return read_all(cx, instances);
    };
    let (params, made_in) = params_of(cx, &bodies);
    // A body of the unit checked again for the program may observe what it didn't: the calls of
    // it were left out.
    let observing = &cx.unit_sums.key_looks.get().observing;
    let more = params
        .iter()
        .any(|(d, ps)| d.0 < cx.unit_base && !ps.is_empty() && observing.binary_search(d).is_err());
    if more {
        return read_all(cx, instances);
    }
    let found = super::compute(cx, instances, &bodies, (&params, &made_in));
    if lazy_std::kept_check() {
        let read = read_all(cx, instances);
        assert!(
            read == found,
            "ICE: what std's unit keeps of its bodies observes other key orders:\n{found:?}\n{read:?}"
        );
    }
    found
}

fn read_all(cx: &mut Ctx, instances: &[(DefId, Vec<TyId>)]) -> Observed {
    let bodies = bodies_of(cx, &|d| lazy_std::walks(cx, d));
    let (params, made_in) = params_of(cx, &bodies);
    super::compute(cx, instances, &bodies, (&params, &made_in))
}

/// The program's bodies, those of the unit as it keeps them; `None` in a check without one.
fn with_kept(cx: &Ctx) -> Option<Bodies> {
    if cx.units_stage != Stage::App {
        return None;
    }
    let of_unit = |d: DefId| {
        let i = d.0 as usize;
        d.0 < cx.unit_base && cx.defs.is_frozen(i) && cx.info.is_frozen(i)
    };
    let mut bodies = bodies_of(cx, &|d| !of_unit(d) && lazy_std::walks(cx, d));
    let kept = cx.unit_sums.key_looks.get().bodies.iter();
    let kept = kept.filter(|(d, _)| of_unit(*d) && lazy_std::walks(cx, *d));
    bodies.extend(kept.map(|(d, b)| (*d, b.clone())));
    Some(bodies)
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Kept { bodies, observing, }
    Body { calls, closures, looks, direct, }
}
