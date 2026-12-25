//! The same answers in std's unit (`crate::units`, #7066): a check of a program over the unit has
//! what std's functions throw and how they take their parameters from the unit itself, and does
//! without the functions whose bodies can't matter to it as a whole-program check does without
//! their check: the walk of the std code the program has (`lazy_std::units_live_set`) leaves them
//! out, and so do the passes that read that code.

use rustc_hash::FxHashSet;

use super::apply::{brings_code, extended, Applied};
use super::file::{Record, PLAIN, SKIPS_BEYOND};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

/// What std's stage finds of its functions ([`super::make()`]'s rules).
#[derive(Clone, Default)]
pub(crate) struct UnitKnown {
    /// The functions whose bodies a program can do without.
    skips: Vec<Skipped>,
    /// The sets of classes of `skips`, by qualified name: a program that extends one of them
    /// has the functions of that set.
    classes: Vec<Vec<String>>,
    /// Of the packages in the unit: whether one brings code std runs without naming it, and the
    /// classes of std theirs extend.
    brings: bool,
    extended: FxHashSet<String>,
}

#[derive(Clone)]
struct Skipped {
    def: DefId,
    flags: u16,
    classes: u32,
}

crate::units::codec::structs! {
    UnitKnown { skips, classes, brings, extended, }
    Skipped { def, flags, classes, }
}

impl UnitKnown {
    /// Of the records `found`, the functions a check can do without; `set` gives a set's names.
    pub(super) fn of(
        cx: &Ctx,
        found: &[(DefId, Record)],
        set: impl Fn(u16) -> Vec<String>,
    ) -> UnitKnown {
        let mut out = UnitKnown {
            brings: brings_code(cx),
            extended: extended(cx),
            ..UnitKnown::default()
        };
        let mut ids = rustc_hash::FxHashMap::default();
        // A generated function stays: the demand for its instances is of those the program's walk
        // reaches (`Ctx::generated_fns`), and its generator reports the types it can't handle.
        let skips = |(d, r): &&(DefId, Record)| {
            r.flags & SKIPS_BEYOND != 0 && cx.generator_of(*d).is_none()
        };
        for (def, r) in found.iter().filter(skips) {
            let classes = *ids.entry(r.classes).or_insert_with(|| {
                out.classes.push(set(r.classes));
                out.classes.len() as u32 - 1
            });
            let (def, flags) = (*def, r.flags);
            out.skips.push(Skipped {
                def,
                flags,
                classes,
            });
        }
        out
    }
}

/// Takes the unit's answers for the program, once its definitions are collected: in a check that
/// nothing lowers, of a program that changes nothing of std (`apply::install`) and brings no code
/// std runs without naming it.
pub(crate) fn plan_unit(cx: &mut Ctx) {
    let on = cx.std_known.usable
        && cx.units_stage == crate::units::Stage::App
        && !crate::body::lazy_std::lowers(cx)
        && !cx.unit_sums.known.brings
        && !brings_code(cx);
    let plain_only = cx.std_known.plain_only || cx.loads_adt("Proxy");
    let mut known = Applied::default();
    (known.on, known.plain_only) = (on, plain_only);
    known.usable = cx.std_known.usable;
    cx.std_known = known;
    if !on {
        return;
    }
    let extended = extended(cx);
    let known = &cx.unit_sums.known;
    let changed: Vec<bool> = (known.classes.iter())
        .map(|names| (names.iter()).any(|n| extended.contains(n) || known.extended.contains(n)))
        .collect();
    let left_out = |s: &&Skipped| {
        !(plain_only && s.flags & PLAIN == 0)
            && !changed.get(s.classes as usize).copied().unwrap_or(true)
    };
    cx.std_known.unit_skips = (known.skips.iter())
        .filter(left_out)
        .map(|s| s.def)
        .collect::<FxHashSet<DefId>>();
}

/// Is the code of definition `d` std's: told without reading a definition of the unit?
pub(super) fn of_std(cx: &Ctx, d: DefId) -> bool {
    let module = match cx.unit_sums.places.get(d.0 as usize) {
        Some(&(_, m)) if d.0 < cx.unit_base && m != crate::units::NO_MODULE => m as usize,
        _ => match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => f.module,
            DefInfo::Global(g) => g.module,
            _ => return false,
        },
    };
    cx.modules[module].is_std
}
