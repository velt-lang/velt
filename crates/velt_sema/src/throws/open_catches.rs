//! What a `catch` takes in a unit's code where a program can make the call in its `try` throw.
//!
//! A `catch` has the type of what its `try` throws, and where that calls functions by name it is what these are
//! found to throw. A unit is checked before there is a program (`crate::units`), and some of its functions throw
//! only what a program makes them throw: the text of a value runs the program's `toString` or its proxy's trap, a
//! method runs its override. A `catch` around such a call was found to take nothing, and a program that made the
//! call throw had to check that function again, and with it all of its own code once more
//! (`super::std_callers`): each program with a `Proxy` did, for one function of std.
//!
//! So a unit's check that finds such a `catch` is made once more in which it takes the one error type
//! ([`Ctx::catches_any_error`]), as one around a call through a value does in every program. It is the same for
//! std and for a package, whose author needn't know of it. The rule is of a function: each `catch` in it takes
//! the one error type, also one around a call that throws nothing.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{DefInfo, ThrowSrc};
use crate::hir::DefId;

/// The functions of a unit that throw what a program makes them throw.
struct Open(FxHashSet<DefId>);

impl Open {
    fn of(cx: &Ctx) -> Open {
        let fns: Vec<DefId> = (cx.info.iter().enumerate())
            .filter(|(_, info)| matches!(info, DefInfo::Fn(_)))
            .map(|(i, _)| DefId(i as u32))
            .filter(|&d| !says(cx, d))
            .collect();
        // Those with another body in a program, and methods it may override.
        let changed = |&d: &DefId| {
            cx.glue_bodies.contains(&d)
                || cx.unit_sums.asked.contains_key(&d)
                || crate::ownership::by_program::may_override(cx, d)
        };
        let mut open = Open(fns.iter().copied().filter(changed).collect());
        // And what calls one of them, through any number of others.
        loop {
            let more: Vec<DefId> = (fns.iter().copied())
                .filter(|d| !open.0.contains(d))
                .filter(|&d| (cx.fn_info(d).throw_srcs.iter()).any(|s| open.is(cx, s)))
                .collect();
            if more.is_empty() {
                return open;
            }
            open.0.extend(more);
        }
    }

    /// Can a program make `s` throw more than the unit's check finds?
    fn is(&self, cx: &Ctx, s: &ThrowSrc) -> bool {
        match s {
            ThrowSrc::Call(d, ..) => self.0.contains(d),
            // A class of the program's may implement the interface.
            ThrowSrc::Slot { iface, slot, .. } => {
                let method = |i: &crate::defs::IfaceInfo| {
                    Some(i.methods.get(*slot as usize)?.throws.is_none())
                };
                cx.iface(*iface).and_then(method).unwrap_or(false)
            }
            // What the type of a value says, or the one error type by rule.
            ThrowSrc::Direct(..)
            | ThrowSrc::Through(..)
            | ThrowSrc::Indirect(..)
            | ThrowSrc::AnyCall(_)
            | ThrowSrc::Defaults(..) => false,
        }
    }
}

/// Is what `d` throws written? No program makes it throw anything else.
fn says(cx: &Ctx, d: DefId) -> bool {
    (cx.fn_info(d).declared_throws).is_some_and(|t| !t.from_body)
}

impl Ctx<'_> {
    /// After the inference of a unit's check: its functions with a `catch` that was found to take less than a
    /// program can make its `try` throw. The next check gives them the one error type.
    pub(super) fn open_catches_grown(&mut self) {
        if !self.makes_unit() || self.fn_sites.is_last() || self.ty.table.one_error.is_none() {
            return;
        }
        let open = Open::of(self);
        let typed = std::mem::take(&mut self.unit_sums.typed_throws);
        let found: Vec<DefId> = (typed.iter())
            .filter(|(_, srcs)| srcs.iter().any(|(s, _)| open.is(self, s)))
            .map(|(d, _)| *d)
            .collect();
        let known = &self.fn_sites.seeds.open_catches;
        self.fn_sites.open = found.into_iter().filter(|d| !known.contains(d)).collect();
        // Asked for alone: every unit has some, and nothing is wrong with them.
        if std::env::var_os("VELT_UNITS_SAY").is_some() {
            for &d in &self.fn_sites.open {
                let name = &self.fn_info(d).name;
                crate::units::at::units_say(format_args!("a catch of any error: `{name}`"));
            }
        }
        self.unit_sums.typed_throws = typed;
    }

    /// Does a `catch` in the body of `d` take the one error type, whatever its `try` is found to throw?
    pub(crate) fn catches_any_error(&self, d: DefId) -> bool {
        self.makes_unit() && self.fn_sites.seeds.open_catches.contains(&d)
    }

    /// The unit is finished: a program's check asks nothing of this.
    pub(crate) fn forget_open_catches(&mut self) {
        self.fn_sites.open = Default::default();
        self.fn_sites.seeds.open_catches = Default::default();
        self.fn_sites.found.open_catches = Default::default();
    }
}
