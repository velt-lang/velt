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

use std::cell::{Cell, OnceCell};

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
    /// May an object of the type with this key be frozen when it is written (`crate::freezable`)?
    Frozen(String),
    /// Does the program freeze objects or arrays of any type that is?
    Freezes,
    /// Or arrays?
    FreezesArrays,
    /// Does a write to a record count what the object it may be a view of refuses
    /// (`crate::throws::record_views`)?
    RecordRefusals,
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
    /// The keys of the freezable types [`decide`] found, for the rounds after it
    /// (`freezable::assume_more`; union views are among `UnionViews::assumed`).
    pub frozen: Vec<String>,
    /// The body being checked was told that the program freezes nothing ([`Asked::Freezes`]): among
    /// what it asked once its check ends (`recheck::leave`).
    pub freezes_asked: Cell<bool>,
    /// Does the program's own source name `Object.freeze` or `Object.isFrozen`, once asked?
    pub freezes_written: OnceCell<bool>,
    /// The writes to records count what a view's object refuses (`Ctx::record_refusals_early`).
    pub refusals: bool,
}

/// Once the bodies are checked, before anything reads what they were told (module docs).
pub(crate) fn decide(cx: &mut Ctx) {
    if cx.body_records.is_none() || cx.for_reload.keeps || cx.units_stage == Stage::Std || off() {
        return;
    }
    let families = cx.union_views_found();
    let frozen = crate::timings::pass("asked early: freezable types", || {
        crate::freezable::found_early(cx)
    });
    let refusals = cx.record_refusals_early();
    if families.is_empty() && frozen.is_empty() && !refusals {
        return;
    }
    let (none, no_arrays) = (!cx.freezes_objects(), !cx.freezes_arrays());
    let arrays = frozen.iter().any(|k| k.ends_with("[]"));
    let asked = |a: &Asked| match a {
        Asked::Family(k) => families.contains(k) || families.contains(&from_any(k)),
        Asked::MadeFamily(_) => false,
        Asked::Frozen(k) => frozen.contains(k) || frozen.contains(&crate::freezable::peer(k)),
        Asked::Freezes => none && !frozen.is_empty(),
        Asked::FreezesArrays => no_arrays && arrays,
        Asked::RecordRefusals => refusals,
    };
    let bodies = crate::body::recheck::askers(cx, asked);
    crate::timings::mark("mark: bodies that asked checked again");
    crate::timings::say(|| {
        let (v, f) = (families.len(), frozen.len());
        let n = bodies.as_ref().map_or(0, Vec::len);
        let r = if refusals {
            ", and what records refuse"
        } else {
            ""
        };
        format!("asked too early: {n} bodies checked again, for {v} union views and {f} freezable types{r}")
    });
    cx.assume_families(families);
    crate::freezable::assume_more(cx, frozen);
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
