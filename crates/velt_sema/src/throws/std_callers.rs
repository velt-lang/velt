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
        let raised = &self.unit_sums.raised.throws;
        let throws = |d: DefId| self.fn_throws(d).is_some();
        let grown = |d: DefId| {
            throws(d)
                && (self.unit_glue.contains(&d)
                    || (raised.contains_key(&d) && raised[&d] != self.fn_info(d).throws))
        };
        // A group's members all throw the same.
        let dispatched: FxHashSet<usize> = (groups.list.iter().enumerate())
            .filter(|(_, g)| {
                g.members.first().is_some_and(|&m| throws(m))
                    && g.members.iter().any(|&m| m.0 >= self.unit_base || grown(m))
            })
            .map(|(i, _)| i)
            .collect();
        let functions = raised
            .keys()
            .chain(&self.unit_glue)
            .any(|&d| grown(d));
        let any_calls = self.any_calls_flagged();
        if dispatched.is_empty() && !functions && !any_calls {
            return vec![];
        }
        let known: FxHashSet<DefId> = known.iter().copied().collect();
        (self.std_code().into_iter())
            .filter(|d| !known.contains(d) && !self.unit_glue.contains(d))
            .filter(|&d| {
                self.fn_info(d).throw_srcs.iter().any(|s| match s {
                    ThrowSrc::Call(g, ..) => {
                        grown(*g) || groups.group_of(*g).is_some_and(|g| dispatched.contains(&g))
                    }
                    ThrowSrc::Slot { iface, slot, .. } => (groups.slot_group(*iface, *slot))
                        .is_some_and(|g| dispatched.contains(&g)),
                    ThrowSrc::AnyCall(_) => any_calls,
                    ThrowSrc::Direct(..) | ThrowSrc::Indirect(..) | ThrowSrc::Defaults(..) => false,
                })
            })
            .collect()
    }
}
