//! A unit with packages made over std's finished one (`VELT_UNITS_OVER`): the packages are checked as a program
//! is, over std frozen, and what they and std then are is a unit again, as if both had been checked together.
//! That takes a third of the time.
//!
//! The two are the same only where the packages change of std what is known to be carried over. [`serves`] says
//! so of a check that ended, and says no to whatever it doesn't know: such packages have their unit made whole.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use super::raised::Raised;
use crate::ctx::Ctx;

static OVER: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicBool = AtomicBool::new(false);
/// How many entries each list of std's own unit has.
static STD: Mutex<Vec<(String, usize)>> = Mutex::new(vec![]);

/// The lists that a unit made over std's was found to have as one made whole: compared with entries in both.
/// A unit with entries in any other list is made whole.
const KNOWN: &str = include_str!("over_lists.txt");

/// Those that may hold less than std's own unit has: each program's check starts them anew.
const STARTED_ANEW: &[&str] = &[
    // `body::kept_literals::assume`.
    "objects.kept_literals.candidates",
    "objects.kept_literals.guards.candidates",
    // `module_state::check_locked_access`; none is the safe answer (`Ctx::forget_over`).
    "lock_free_callbacks",
    "viewless_callbacks",
];

/// Is the check at work one of packages over std's finished unit, whose outcome is a unit too?
pub(crate) fn over() -> bool {
    OVER.load(Relaxed)
}

/// May one begin? Not where these packages were found not to be served.
pub(crate) fn wanted() -> bool {
    std::env::var_os("VELT_UNITS_OVER").is_some() && !REFUSED.load(Relaxed)
}

/// Is the unit with a program's packages, if this process makes one, to be made over std's own?
pub fn units_over_wanted() -> bool {
    super::at::may_have_packages() && wanted()
}

pub(crate) fn begin() {
    OVER.store(true, Relaxed);
}

/// Std's own unit is loaded, as `cx`.
pub(crate) fn note_std(cx: &Ctx) {
    *STD.lock().unwrap_or_else(|e| e.into_inner()) = super::codec::unit::saved_lists(cx);
}

/// The unit is to be made whole, for `why`: the check starts again.
pub(crate) fn refuse(why: &str) {
    super::at::units_say(format_args!(
        "the unit with the packages is made whole: {why}"
    ));
    REFUSED.store(true, Relaxed);
}

/// Ends a check over std's unit. Was it refused, so that all is to be checked again?
pub(crate) fn end() -> bool {
    OVER.swap(false, Relaxed) && REFUSED.load(Relaxed)
}

/// Is the unit `cx`, finished over std's, what a whole check of both makes? `Err`: why that isn't known.
/// `raised`: what the packages raised of std.
pub(crate) fn serves(cx: &Ctx, raised: &[(&'static str, usize)]) -> Result<(), String> {
    // Tests compare what such a unit lacks.
    if std::env::var_os("VELT_UNITS_OVER").is_some_and(|v| v == "force") {
        return Ok(());
    }
    if let Some((what, _)) = raised.iter().find(|(_, n)| *n > 0) {
        return Err(format!("the packages change {what} of std"));
    }
    let known: rustc_hash::FxHashSet<&str> = KNOWN.lines().collect();
    let now = super::codec::unit::saved_lists(cx);
    if let Some(to) = std::env::var_os("VELT_UNITS_NAMES") {
        let names: std::collections::BTreeSet<&str> = now
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(l, _)| &**l)
            .collect();
        let _ = std::fs::write(
            to,
            names
                .into_iter()
                .map(|l| format!("{l}\n"))
                .collect::<String>(),
        );
    }
    if let Some((list, _)) = now.iter().find(|(l, n)| *n > 0 && !known.contains(&**l)) {
        return Err(format!("what it needs of `{list}` isn't known"));
    }
    let now: rustc_hash::FxHashMap<&str, usize> = now.iter().map(|(l, n)| (&**l, *n)).collect();
    let std = STD.lock().unwrap_or_else(|e| e.into_inner());
    let less = std.iter().find(|(list, had)| {
        !list.ends_with('?')
            && now.get(&**list).copied().unwrap_or(0) < *had
            && !STARTED_ANEW.contains(&&**list)
    });
    match less {
        Some((list, had)) => Err(format!("`{list}` has less than std's own {had}")),
        None => Ok(()),
    }
}

/// What the packages raised of std that isn't known to be carried over, by kind. (Known are the modes of an
/// interface's slots, what functions throw, and which functions call one of these.)
pub(crate) fn unknown(raised: &Raised) -> Vec<(&'static str, usize)> {
    let Raised {
        slots: _,
        throws: _,
        callers: _,
        fns,
        demoted,
        vtables,
        added,
        added_fills,
        fixed,
        shares,
    } = raised;
    vec![
        ("the modes of functions", fns.len()),
        ("functions used as values", demoted.len()),
        ("the methods of classes", vtables.len()),
        ("which methods are overridden", added.len()),
        ("the defaults of methods", added_fills.len()),
        ("which modes are fixed", fixed.len()),
        ("which closures share", shares.len()),
    ]
}
