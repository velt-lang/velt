//! In the app's stage of a check by units, std's functions that throw what the program makes
//! them throw. std's unit inferred their error types before any program existed; a whole-program
//! check infers them with the program's functions, so the app's inference takes them in
//! ([`Ctx::std_throw_callers`]) and raises what std's check gave them (`units::raised`).

use rustc_hash::FxHashSet;

use super::groups::Groups;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::DefId;

impl Ctx<'_> {
    /// std's functions, of those the program has, that call what the program made throw, with
    /// the error types found so far; those in `known` left out. What the program makes throw:
    /// - a std function the inference raised (an override's error joins its group, or it calls
    ///   another such function);
    /// - a std function whose body is checked for the program (`units::glue`);
    /// - a dispatch group with a member of the program's;
    /// - a call through `any` std makes for the program, in a program whose calls through `any`
    ///   throw (`any_calls`).
    pub(super) fn std_throw_callers(&self, groups: &Groups, known: &[DefId]) -> Vec<DefId> {
        if self.units_stage != crate::units::Stage::App {
            return vec![];
        }
        let grown = Grown::new(self, groups);
        if grown.nothing() {
            return vec![];
        }
        let known: FxHashSet<DefId> = known.iter().copied().collect();
        (self.std_code().into_iter())
            .filter(|d| !known.contains(d) && !self.unit_glue.contains(d))
            .filter(|&d| (self.fn_info(d).throw_srcs.iter()).any(|s| grown.src(self, groups, s)))
            .collect()
    }

    /// After inference: std's functions the program has with a `catch` whose `try` calls what
    /// the program made throw. std's unit gave the `catch` its variable's type, and what an
    /// error is stored as there: the next check checks their bodies for the program
    /// (`units::glue`).
    pub(super) fn std_catches_grown(&mut self, groups: &Groups) {
        // In one context too: std's bodies were checked before the program's (#5128).
        if app_base(self).is_none() || self.fn_sites.is_last() {
            return;
        }
        let grown = Grown::new(self, groups);
        if grown.nothing() {
            return;
        }
        let caught = std::mem::take(&mut self.unit_sums.caught);
        let again: Vec<DefId> = (caught.iter())
            .filter(|(d, _)| !self.unit_glue.contains(d) && crate::body::lazy_std::walks(self, **d))
            .filter(|(_, srcs)| srcs.iter().any(|s| grown.src(self, groups, s)))
            .map(|(d, _)| *d)
            .collect();
        self.unit_sums.caught = caught;
        for d in again {
            self.fn_sites.grew |= self.fn_sites.found.std_catches.insert(d);
        }
    }
}

/// What of std the program makes throw, as inferred so far ([`Ctx::std_throw_callers`]).
struct Grown {
    /// The dispatch groups with a member of the program's or one it raised.
    groups: FxHashSet<usize>,
    /// Some function of std's unit throws more for the program.
    functions: bool,
    any_calls: bool,
}

impl Grown {
    fn new(cx: &Ctx, groups: &Groups) -> Grown {
        let base = app_base(cx).unwrap_or(cx.unit_base);
        // A group's members all throw the same.
        let dispatched = (groups.list.iter().enumerate())
            .filter(|(_, g)| {
                g.members
                    .first()
                    .is_some_and(|&m| cx.fn_throws(m).is_some())
                    && (g.members.iter()).any(|&m| m.0 >= base || function(cx, m))
            })
            .map(|(i, _)| i)
            .collect();
        let raised = &cx.unit_sums.raised.throws;
        Grown {
            groups: dispatched,
            functions: raised.keys().chain(&cx.unit_glue).any(|&d| function(cx, d)),
            any_calls: cx.any_calls_flagged(),
        }
    }

    fn nothing(&self) -> bool {
        self.groups.is_empty() && !self.functions && !self.any_calls
    }

    /// Does the program make `s`, a source in std's code, throw?
    fn src(&self, cx: &Ctx, groups: &Groups, s: &ThrowSrc) -> bool {
        let in_group = |g: Option<usize>| g.is_some_and(|g| self.groups.contains(&g));
        match s {
            ThrowSrc::Call(g, ..) => function(cx, *g) || in_group(groups.group_of(*g)),
            ThrowSrc::Slot { iface, slot, .. } => in_group(groups.slot_group(*iface, *slot)),
            ThrowSrc::AnyCall(_) => self.any_calls,
            ThrowSrc::Direct(..) | ThrowSrc::Indirect(..) | ThrowSrc::Defaults(..) => false,
        }
    }
}

/// Where the program's definitions start in a check by units whose std bodies were checked before
/// the program's: the app's stage, and a check of both units in one context once std's end is
/// marked (`Ctx::both_std_end`). `None` in any other check.
fn app_base(cx: &Ctx) -> Option<u32> {
    match cx.units_stage {
        crate::units::Stage::App => Some(cx.unit_base),
        crate::units::Stage::Both if cx.units && cx.both_std_end > 0 => Some(cx.both_std_end),
        _ => None,
    }
}

/// Is `d` a function of std's that throws what the program made it throw: raised by the
/// inference, or checked for the program?
fn function(cx: &Ctx, d: DefId) -> bool {
    let raised = &cx.unit_sums.raised.throws;
    cx.fn_throws(d).is_some()
        && (cx.unit_glue.contains(&d)
            || (raised.contains_key(&d) && raised[&d] != cx.fn_info(d).throws))
}
