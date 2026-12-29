//! In the app's stage of a check by units, std's functions that throw what the program makes
//! them throw. std's unit inferred their error types before any program existed; a whole-program
//! check infers them with the program's functions, so the app's inference takes them in
//! ([`Ctx::std_throw_callers`]) and raises what std's check gave them (`units::raised`).

use rustc_hash::FxHashSet;

use super::groups::Groups;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId};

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

    /// After inference: std's functions the program has that give a type what a call throws, of a
    /// call the program made throw more: a `catch` its variable's, an async call or one through
    /// an interface the `E` of its `Promise<T, E>` (a program's own `ByteStream` under std's
    /// TLS). std's unit gave them the types, and what an error is stored as there: the next check
    /// checks their bodies for the program (`units::glue`). Not where the type given has the
    /// errors already (`read(): Promise<T, IoError>` of an interface, which every server
    /// implements with a method that throws an `IoError`): the body stays as it is, and the
    /// program is spared a check of all of it.
    pub(super) fn std_types_grown(&mut self, groups: &Groups) {
        let app = self.units_stage == crate::units::Stage::App;
        if !app || self.fn_sites.is_last() {
            return;
        }
        let grown = Grown::new(self, groups);
        if grown.nothing() {
            return;
        }
        let typed = std::mem::take(&mut self.unit_sums.typed_throws);
        let more: Vec<(DefId, ThrowSrc, Option<TyId>)> = (typed.iter())
            .filter(|(d, _)| !self.unit_glue.contains(d) && crate::body::lazy_std::walks(self, **d))
            .flat_map(|(d, srcs)| srcs.iter().map(|s| (*d, s)))
            .filter(|(_, (s, _))| grown.src(self, groups, s))
            .map(|(d, (s, given))| (d, s.clone(), *given))
            .collect();
        self.unit_sums.typed_throws = typed;
        for (d, src, given) in more {
            let now = super::infer::src_final(self, &src);
            // A check that makes a unit has no program, so nothing is stored into a trap.
            let now = match self.makes_unit() {
                true => self.assume_trap_vars_empty(now),
                false => now,
            };
            let given = self.canon_error(given);
            if self.join_errors(given, now) == given {
                continue;
            }
            if self.fn_sites.found.std_catches.insert(d) {
                self.fn_sites.grew = true;
                self.say_checked_again(d, &src);
            }
        }
    }

    /// With `VELT_UNITS_SAY`: which function of the unit costs the program one more check of all of its code,
    /// and the call the program made throw more.
    fn say_checked_again(&self, d: DefId, src: &ThrowSrc) {
        let what = match src {
            ThrowSrc::Call(g, ..) => format!("`{}`", self.fn_info(*g).name),
            ThrowSrc::Slot { iface, slot, .. } => match self.iface(*iface) {
                Some(i) => format!("`{}.{}`", i.name, i.methods[*slot as usize].name),
                None => "a method".to_string(),
            },
            _ => "a value of type any".to_string(),
        };
        let name = &self.fn_info(d).name;
        crate::units::at::units_say(format_args!(
            "one more round: `{name}` has the type of what its call of {what} throws, and the program made that more"
        ));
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
        // A group's members all throw the same.
        let dispatched = (groups.list.iter().enumerate())
            .filter(|(_, g)| {
                g.members
                    .first()
                    .is_some_and(|&m| cx.fn_throws(m).is_some())
                    && (g.members.iter()).any(|&m| m.0 >= cx.unit_base || function(cx, m))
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
            ThrowSrc::Direct(..)
            | ThrowSrc::Through(..)
            | ThrowSrc::Indirect(..)
            | ThrowSrc::Defaults(..) => false,
        }
    }
}

/// Is `d` a function of std's that throws what the program made it throw: raised by the
/// inference, or checked for the program and found to throw something else than in std's unit
/// (whose stubs keep that)?
fn function(cx: &Ctx, d: DefId) -> bool {
    let raised = &cx.unit_sums.raised.throws;
    // `never` is what a function found to throw nothing has, or none.
    let some = |t: Option<TyId>| t.filter(|&t| t != cx.ty.never);
    let now = some(cx.fn_throws(d));
    let of_unit = |t: Option<TyId>| some(t) != now;
    now.is_some()
        && ((cx.unit_glue.contains(&d) && unit_throws(cx, d).is_none_or(of_unit))
            || (raised.contains_key(&d) && of_unit(cx.fn_info(d).throws)))
}

/// What std's unit has its function `d` throw; `None` where its stub isn't kept, as for a closure
/// that checking a body of the unit again made for the program.
fn unit_throws(cx: &Ctx, d: DefId) -> Option<Option<TyId>> {
    let i = d.0 as usize;
    let kept = i < cx.std_stubs.len() && cx.std_stubs.holds(i);
    match kept.then(|| &cx.std_stubs[i]) {
        Some(Some(crate::hir::Def::Fn(f))) => Some(f.throws),
        _ => None,
    }
}
