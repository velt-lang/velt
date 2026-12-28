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
use crate::units::codec::words::Words;

/// What std's stage finds of its functions ([`super::make()`]'s rules).
#[derive(Clone, Default)]
pub(crate) struct UnitKnown {
    /// Per definition of the unit: 0, or [`LEFT_OUT`] for a function whose body a program can do
    /// without, with [`PLAIN_ONE`] where it is a plain one and its set of `classes` above.
    skips: Words,
    /// The sets of classes of `skips`, by qualified name: a program that extends one of them
    /// has the functions of that set.
    classes: Vec<Vec<String>>,
    /// Of the packages in the unit: whether one brings code std runs without naming it, and the
    /// classes of std theirs extend.
    brings: bool,
    /// The unit holds packages too.
    packages: bool,
    extended: FxHashSet<String>,
}

const LEFT_OUT: u32 = 1;
const PLAIN_ONE: u32 = 2;
const SET_BITS: u32 = 2;

crate::units::codec::structs! {
    UnitKnown { skips, classes, brings, packages, extended, }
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
            packages: cx.modules.iter().any(|m| !m.is_std),
            extended: extended(cx),
            ..UnitKnown::default()
        };
        let mut ids = rustc_hash::FxHashMap::default();
        let mut skips = vec![0; cx.info.len()];
        // A generated function stays: the demand for its instances is of those the program's walk
        // reaches (`Ctx::generated_fns`), and its generator reports the types it can't handle.
        let skipped = |(d, r): &&(DefId, Record)| {
            r.flags & SKIPS_BEYOND != 0 && cx.generator_of(*d).is_none()
        };
        for (def, r) in found.iter().filter(skipped) {
            let classes = *ids.entry(r.classes).or_insert_with(|| {
                out.classes.push(set(r.classes));
                out.classes.len() as u32 - 1
            });
            let plain = if r.flags & PLAIN != 0 { PLAIN_ONE } else { 0 };
            skips[def.0 as usize] = LEFT_OUT | plain | classes << SET_BITS;
        }
        out.skips = skips.into();
        out
    }

    /// Those of std's finished unit, `self`, with packages checked over it: a program can do without none of
    /// the packages' functions, which only a check of them all could tell (`units::over`).
    pub(super) fn with_packages(self, cx: &Ctx) -> UnitKnown {
        let of_std = (0..cx.info.len()).map(|i| self.skips.get(i).unwrap_or(0));
        UnitKnown {
            skips: of_std.collect::<Vec<_>>().into(),
            brings: self.brings || brings_code(cx),
            packages: true,
            extended: extended(cx),
            classes: self.classes,
        }
    }

    /// May a check do without the body of the unit's function `d`?
    #[cfg(test)]
    pub(crate) fn may_leave_out(&self, d: DefId) -> bool {
        self.left_out(d, false).is_some()
    }

    /// Does the unit hold packages beside std?
    pub(crate) fn packages(&self) -> bool {
        self.packages
    }

    /// The set of classes of function `d` when a program can do without its body: all of them
    /// can, or with `plain_only` those with plain parameters.
    fn left_out(&self, d: DefId, plain_only: bool) -> Option<usize> {
        let word = self.skips.get(d.0 as usize).filter(|w| w & LEFT_OUT != 0)?;
        (!plain_only || word & PLAIN_ONE != 0).then_some((word >> SET_BITS) as usize)
    }
}

/// Takes the unit's answers for the program, once its definitions are collected: in a check that
/// nothing lowers, of a program that changes nothing of std (`apply::install`) and brings no code
/// std runs without naming it.
pub(crate) fn plan_unit(cx: &mut Ctx) {
    let on = cx.std_known.usable
        && cx.units_stage == crate::units::Stage::App
        && !crate::body::lazy_std::lowers(cx)
        // A unit is to have them for programs that can't.
        && !cx.makes_unit()
        && !cx.unit_sums.known.brings
        && !brings_code(cx);
    let mut known = Applied::default();
    (known.on, known.usable) = (on, cx.std_known.usable);
    known.plain_only = cx.std_known.plain_only || cx.loads_adt("Proxy");
    if on {
        let extended = extended(cx);
        let unit = &cx.unit_sums.known;
        known.unit_changed = (unit.classes.iter())
            .map(|names| (names.iter()).any(|n| extended.contains(n) || unit.extended.contains(n)))
            .collect();
    }
    cx.std_known = known;
}

/// Is what the unit's function `d` throws the same in every program, so that nobody has to look
/// through what it calls? A whole-program check has such a function's errors as declared
/// (`apply::function`).
pub(crate) fn settled(cx: &Ctx, d: DefId) -> bool {
    left_out(cx, d)
}

/// Can a check over the unit do without the body of its function `d`?
pub(super) fn left_out(cx: &Ctx, d: DefId) -> bool {
    let known = &cx.std_known;
    known.on
        && d.0 < cx.unit_base
        && (cx.unit_sums.known.left_out(d, known.plain_only))
            .is_some_and(|set| known.unit_changed.get(set) == Some(&false))
}

/// Is the code of definition `d` std's: told without reading a definition of the unit?
pub(super) fn of_std(cx: &Ctx, d: DefId) -> bool {
    let module = match cx.unit_sums.places.get(d.0 as usize) {
        Some((_, m)) if d.0 < cx.unit_base && m != crate::units::NO_MODULE => m as usize,
        _ => match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => f.module,
            DefInfo::Global(g) => g.module,
            _ => return false,
        },
    };
    cx.modules[module].is_std
}
