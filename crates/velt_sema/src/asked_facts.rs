//! What bodies asked of the whole program before the answer was known, and those bodies checked
//! again once it is.
//!
//! Some of what a body's check asks takes every body to answer: whether the program makes a view of
//! a union (`crate::union_views`). A body checked before is told "no". Where the answer comes out
//! otherwise, the program was checked once more, every body of it, though few had asked.
//!
//! So each body notes what it was told no of ([`Asked`], in lists of its own: `body::notes`), and
//! once all bodies are checked [`decide`] asks, before anything after them has read an answer. What
//! was found holds for the rest of the round, and the bodies that asked about it are checked again in
//! their places, as a reload checks edited ones (`recheck::check_again`). The end of the round asks
//! again, as it did before: what is found only there takes a round, and so does a body whose new
//! check gives other code another type to read, or a question from outside the bodies, as of a class
//! field's initializer ([`Again::refused`]).
//!
//! `VELT_ASKED_ROUND=1` turns this off, for the tests that compare the two.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::union_views::{from_any, FamilyKey};
use crate::units::Stage;

/// What a body asked and was told no of, or did that the answer depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// Is a view made of a union of this family?
    Family(FamilyKey),
    /// The body makes one.
    MadeFamily(FamilyKey),
}

/// Bodies checked again, and what that needs to know of the check so far.
#[derive(Clone, Default)]
pub(crate) struct Again {
    /// [`decide`] has them checked now.
    pub asking: bool,
    /// That could not be done in this round: another one starts, with what was found.
    pub refused: bool,
    /// The functions whose errors a body's check read (`throws::srcs_now`).
    pub throws_read: FxHashSet<DefId>,
    /// A std module was demanded that the check could not load (it loads none: a kept check's
    /// clone, `crate::kept`).
    pub std_missed: bool,
}

/// Once the bodies are checked, before anything reads what they were told (module docs).
pub(crate) fn decide(cx: &mut Ctx) {
    if cx.body_records.is_none() || cx.for_reload.keeps || cx.units_stage == Stage::Std || off() {
        return;
    }
    let families = cx.union_views_found();
    if families.is_empty() {
        return;
    }
    let asked = |a: &Asked| match a {
        Asked::Family(k) => families.contains(k) || families.contains(&from_any(k)),
        Asked::MadeFamily(_) => false,
    };
    let bodies = crate::body::recheck::askers(cx, asked);
    crate::timings::mark("mark: bodies that asked checked again");
    crate::timings::say(|| {
        let (n, v) = (bodies.as_ref().map_or(0, Vec::len), families.len());
        format!("asked too early: {n} bodies checked again, for {v} union views")
    });
    cx.assume_families(families);
    let refused = match &bodies {
        None => Some("code outside the bodies asked".to_string()),
        Some(b) if b.is_empty() => None,
        Some(b) => again(cx, b),
    };
    if let Some(why) = refused {
        crate::timings::say(|| format!("asked too early: another round, as {why}"));
        cx.again.refused = true;
    }
}

/// Checks `bodies` again; why that can't stand, if it can't.
fn again(cx: &mut Ctx, bodies: &[DefId]) -> Option<String> {
    cx.again.asking = true;
    let done = crate::body::recheck::check_again(cx, bodies, |_, _| Ok(()));
    let refused = done.err().or_else(|| {
        crate::body::lazy_std::walk_checked(cx, bodies);
        cx.recheck_refused()
    });
    cx.again.asking = false;
    refused
}

fn off() -> bool {
    std::env::var_os("VELT_ASKED_ROUND").is_some_and(|v| v == "1")
}
