//! A unit with packages made over std's finished one: the packages are checked as a program is, over std frozen,
//! and what they and std then are is a unit again, as if both had been checked together. For a package of
//! 370 kB that takes 1.6 s in place of 3.8. (`VELT_UNITS_OVER=off`: not. `force`: whatever is known of it, for tests.)
//!
//! The two are the same only where the packages change of std what is known to be carried over. [`serves`] says
//! so of a check that ended, and says no to whatever it doesn't know: such packages have their unit made whole.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use super::raised::Raised;
use crate::ctx::Ctx;

static OVER: AtomicBool = AtomicBool::new(false);
/// One was made in this process, or refused: another isn't tried.
static TRIED: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicBool = AtomicBool::new(false);
/// How many entries each list of std's own unit has.
static STD: Mutex<Vec<(String, usize)>> = Mutex::new(vec![]);
/// What the packages changed of std that isn't known to be carried over ([`unknown`]).
static RAISED: Mutex<Vec<&'static str>> = Mutex::new(vec![]);

/// The lists that a unit made over std's was found to have as one made whole: compared with entries in both.
/// A unit with entries in any other list is made whole.
const KNOWN: &str = include_str!("over_lists.txt");

/// Those it doesn't matter of what such a unit has: each program's check starts them anew.
const STARTED_ANEW: &[&str] = &[
    // `body::kept_literals::assume`.
    "objects.kept_literals.candidates",
    "objects.kept_literals.guards.candidates",
    // `module_state::check_locked_access`; none is the safe answer (`Ctx::forget_over`).
    "lock_free_callbacks",
    "viewless_callbacks",
    // `lazy_std::live_units::walk_units_program`, which marks the hooks of `lazy.asked_hooks` again.
    "lazy.live.live",
    "lazy.live.todo",
    // Has lowering check itself, in a debug compiler.
    "lazy.live.check?",
];

/// Why a program makes no unit though its packages could be in one.
pub(crate) const WRITES: &str = "the program writes a member std reads";

/// Does it not matter what `list` holds?
fn started_anew(list: &str) -> bool {
    // `throws::FnSites::reseed`: what the check of a program finds, for the round it is in.
    let of_a_round = [
        "fn_sites.found.",
        "fn_sites.seeds.",
        "fn_sites.solved",
        "fn_sites.indirect",
    ];
    STARTED_ANEW.contains(&list) || of_a_round.iter().any(|at| list.starts_with(at))
}

/// Is the check at work one of packages over std's finished unit, whose outcome is a unit too?
pub(crate) fn over() -> bool {
    OVER.load(Relaxed)
}

fn asked(how: &str) -> bool {
    std::env::var_os("VELT_UNITS_OVER").is_some_and(|v| v == how)
}

/// Do tests ask for it whatever is known of it, to compare what such a unit lacks? Then std's own is made first
/// where there is none.
pub(crate) fn forced() -> bool {
    asked("force")
}

/// May one begin? By the process that makes the unit alone (`units::made`): one that goes on with a program
/// would have to load what it made.
pub(crate) fn wanted() -> bool {
    let makes = super::made::makes_only_packages() && !asked("off");
    (makes || forced()) && !TRIED.load(Relaxed)
}

/// Is the unit with a program's packages, if this process makes one, to be made over std's own?
pub fn units_over_wanted() -> bool {
    super::at::may_have_packages() && wanted()
}

/// The check of packages over std's unit `std` begins.
pub(crate) fn begin(std: &Ctx) {
    *STD.lock().unwrap_or_else(|e| e.into_inner()) = super::codec::unit::saved_lists(std);
    OVER.store(true, Relaxed);
    TRIED.store(true, Relaxed);
}

/// The check of packages ended in `cx`: makes the unit and writes it to `to`. `Err`: why this way doesn't serve
/// them. Packages that can't be in a unit are left to whoever looks at `at::again`.
pub(crate) fn finish(
    mut cx: Ctx,
    assumed: &crate::body::lazy_std::Assumed,
    brands: &crate::defined_props::Brands,
    to: &std::path::Path,
) -> Result<(), String> {
    if cx.diags.iter().any(|d| d.is_error()) {
        return Err("they have errors".into());
    }
    if let Some(what) = super::fit::unknown_to_packages(&cx, assumed) {
        return Err(format!("one of them {what}"));
    }
    if super::at::again() {
        return Ok(());
    }
    cx.units_stage = super::Stage::Std;
    cx.forget_over();
    super::finish_std(&mut cx);
    if super::disk::direct_writes_differ(&cx, brands) {
        super::made::refuse(super::made::Refused::ForTheProgram(WRITES.into()));
        return Ok(());
    }
    serves(&cx)?;
    super::disk::save(to, &cx);
    super::at::units_say(format_args!(
        "the unit with the packages is made over std's unit"
    ));
    Ok(())
}

/// The unit is to be made whole, for `why`: the check starts again.
pub(crate) fn refuse(why: &str) {
    super::at::units_say(format_args!(
        "the unit with the packages is made whole: {why}"
    ));
    REFUSED.store(true, Relaxed);
}

/// Ends a check over std's unit. Is all to be checked again: the packages because this way doesn't serve them,
/// or the program, which starts from the unit there is now? (Packages that can't be in one at all are
/// taken out by whoever asked for the check, `at::again`.)
pub(crate) fn end() -> bool {
    let refused = REFUSED.swap(false, Relaxed);
    let more = refused || !super::made::makes_only_packages();
    OVER.swap(false, Relaxed) && more && !super::at::again()
}

/// The packages are checked: from here on their passes write std's definitions too, as after the check of a program
/// (`crate::analysis`), and what they raised of std is written first (`units::raised`).
pub(crate) fn write_raised(cx: &mut Ctx) {
    let kinds: Vec<&'static str> = (unknown(&cx.unit_sums.raised).into_iter())
        .filter(|(_, n)| *n > 0)
        .map(|(what, _)| what)
        .collect();
    *RAISED.lock().unwrap_or_else(|e| e.into_inner()) = kinds;
    super::modes::declared_of_raised(cx);
    cx.thaw_defs();
    super::raised::apply(cx);
}

/// Is the unit `cx`, finished over std's, what a whole check of both makes? `Err`: why that isn't known.
fn serves(cx: &Ctx) -> Result<(), String> {
    // Tests compare what such a unit lacks.
    if forced() {
        return Ok(());
    }
    let raised = RAISED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(what) = raised.first() {
        return Err(format!("the packages change {what} of std"));
    }
    let known: rustc_hash::FxHashSet<&str> = KNOWN.lines().collect();
    let now = super::codec::unit::saved_lists(cx);
    let unknown = (now.iter())
        .filter(|(l, n)| *n > 0 && !known.contains(&**l) && !started_anew(l))
        .map(|(l, _)| format!("what it needs of `{l}` isn't known"));
    let has: rustc_hash::FxHashMap<&str, usize> = now.iter().map(|(l, n)| (&**l, *n)).collect();
    let std = STD.lock().unwrap_or_else(|e| e.into_inner());
    let less = (std.iter())
        .filter(|(list, had)| {
            let n = has.get(&**list).copied().unwrap_or(0);
            // A flag, whose name ends so, is no list.
            n < *had && !list.ends_with('?') && !started_anew(list)
        })
        .map(|(list, had)| format!("`{list}` has less than std's own {had}"));
    let why: Vec<String> = unknown.chain(less).collect();
    match why.is_empty() {
        true => Ok(()),
        false => Err(why.join(", ")),
    }
}

/// What the packages raised of std that isn't known to be carried over, by kind. (Known are the modes of an
/// interface's slots, what functions throw, and which functions call one of these.)
fn unknown(raised: &Raised) -> Vec<(&'static str, usize)> {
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
