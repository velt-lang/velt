//! `VELT_WHY=1`: whether a check or build went by std's unit, in one line the driver prints at its end:
//! `units: used: ...` with how many functions the unit gave and how many were checked again, or `units:
//! not used: <why>`. A program that gains nothing from the unit is told so by nothing else.

use std::collections::HashSet;
use std::fmt::Arguments;
use std::sync::{Mutex, MutexGuard, OnceLock};

use super::Stage;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// What the last check of this process did with the unit.
#[derive(Default)]
struct Last {
    /// The answer: the counts, or why not.
    line: Option<String>,
    /// The functions checked beside the unit, by whose they are ([`Whose`]), each once however many
    /// rounds checked it.
    checked: [HashSet<DefId>; 3],
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

fn last() -> MutexGuard<'static, Option<Last>> {
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}

/// Is the line asked for?
pub fn units_why() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_WHY").is_some_and(|v| v == "1"))
}

/// The unit is not used, for `why`; the last reason counts. Said as [`super::at::units_say`] says it.
pub fn units_not_used(why: Arguments) {
    super::at::units_say(why);
    if units_why() {
        let line = Some(format!("not used: {why}"));
        *last() = Some(Last {
            line,
            ..Last::default()
        });
    }
}

/// Whose function a check by the unit checks itself.
#[derive(Clone, Copy)]
enum Whose {
    Std,
    Package,
    Program,
}

/// Function `d` is checked.
pub(crate) fn note_checked(cx: &Ctx, d: DefId) {
    if !units_why() || cx.units_stage != Stage::App {
        return;
    }
    let m = &cx.modules[cx.fn_info(d).module];
    let whose = match () {
        _ if m.is_std => Whose::Std,
        _ if m.is_dependency() => Whose::Package,
        _ => Whose::Program,
    };
    last().get_or_insert_default().checked[whose as usize].insert(d);
}

/// A check by the unit starts: what one before it counted is not its.
pub(crate) fn note_start() {
    if units_why() {
        *last() = None;
    }
}

/// The check `cx` by the unit is done. The unit gave the functions of its that the program reaches
/// and that were not checked again.
pub(crate) fn note_used(cx: &mut Ctx) {
    if !units_why() || cx.units_stage != Stage::App {
        return;
    }
    let live = crate::body::lazy_std::units_live_set(cx);
    let mut last = last();
    let last = last.get_or_insert_default();
    let [std, packages, program] = &last.checked;
    let given = |d: &&DefId| {
        let place = cx.unit_sums.places.get(d.0 as usize);
        let of_unit = d.0 < cx.unit_base && place.is_some_and(|(kind, _)| kind == super::kind::FN);
        of_unit && !std.contains(d) && !packages.contains(d)
    };
    let given = live.iter().filter(given).count();
    last.line = Some(format!(
        "used: {given} functions from std's unit; checked: {} of std's again, {} of packages', {} of the program's own",
        std.len(),
        packages.len(),
        program.len()
    ));
}

/// The line for what was done since the last call, `why_not` telling the reason where no check
/// did. `None` when it isn't asked for.
pub fn take_units_why(why_not: impl FnOnce() -> String) -> Option<String> {
    if !units_why() {
        return None;
    }
    let line = last().take().and_then(|l| l.line);
    let line = line.unwrap_or_else(|| format!("not used: {}", why_not()));
    Some(format!("units: {line}"))
}

/// `f`, a build inside a check whose line is not the program's.
pub fn units_why_apart<T>(f: impl FnOnce() -> T) -> T {
    if !units_why() {
        return f();
    }
    let before = last().take();
    let made = f();
    *last() = before;
    made
}
