//! The rounds of a check: the whole check runs again while what one round found changes what
//! the program is checked with (`whole_check.rs` `check_timed`): grown error sets of function types
//! (`throws::fn_types`), new families of union views (`union_views`), the sharing retry, std
//! bodies known too late (`body::lazy_std`), and doubted error-set variables (`FnSites`).
//! Factored out so a check by units (`crate::units`) can run the rounds of one unit.

use std::cell::RefCell;

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::object_copies::left_out;
use crate::{
    body, error_count, generated, generating, retry_sharing, script_locals, throws, timings,
    union_views, Checked,
};

mod going_on;
pub(crate) use going_on::{keys, Kept};

/// How many times at most a program is checked again for the error types of function types
/// written without `throws`. The sets are propagated within one check's inference, so one more
/// check is usually enough (a `catch` that rethrows its variable throws what its `try` body's
/// sources throw in that inference, `body::expr::errors`, so a chain of such closures needs no
/// check per closure); another one is needed when the sets change what a check infers from them
/// before inference (an async function's rejection type, a `catch` variable narrowed by its
/// type), or when a value whose type holds a set is stored somewhere else: one per such step.
/// The sets only grow, by what the program's functions throw, so they settle by themselves, and
/// this is a guard far above what programs need (sigx's data loading: 10). A check that stops
/// before that costs more, not less: what is left reports errors, and a program with typed
/// proxies or calls through `any` is then checked from the start without their errors, up to
/// five times over, so that its `catch`es no longer take them.
pub(crate) const FN_SITE_ROUNDS: usize = 32;

/// Rounds of checking that add families of union views (`union_views`): one per family a
/// view is first made of in a `<view>` arm (converting a view to a wider union) at most; after
/// the last, a use without an arm is an error.
const VIEW_ROUNDS: usize = 4;

/// How a round starts: its name, whether borrows are held, the error-set seeds, whether it is
/// the last, and the union-view families assumed.
pub(crate) type NewCx<'a, 'm> = dyn Fn(
        &'static str,
        bool,
        &throws::FnTypeSeeds,
        bool,
        &union_views::Families,
    ) -> (Ctx<'m>, Option<DefId>)
    + 'a;

/// The name of the rounds in which the throws sets of function types grow.
pub(crate) const GROWN: &str = "round: grown throws sets";

/// Do rounds go on from one another ([`going_on`])? Not with `VELT_WHOLE_ROUNDS` set, which checks
/// everything in every round, to compare.
pub(crate) fn may_go_on() -> bool {
    std::env::var_os("VELT_WHOLE_ROUNDS").is_none_or(|v| v.is_empty())
}

/// Collects the program with the given sets, and the type table of the round it goes on from
/// ([`going_on`]).
pub(crate) type Collect<'a, 'm> =
    dyn Fn(&throws::FnTypeSeeds, &union_views::Families, bool, crate::types::Types) -> Ctx<'m> + 'a;

/// What a round needs to go on from the last whole one ([`going_on`]).
pub(crate) struct GoingOn<'a, 'm> {
    /// The last whole round that could be gone on from.
    pub kept: &'a RefCell<Option<Kept<'m>>>,
    pub collect: &'a Collect<'a, 'm>,
}

/// The rounds of a check, each started by `new_cx`, until none finds more: the last round's
/// context, entry and bound generated code, or the check's result when it stops early (errors,
/// a generator that stopped, a demand for generated code).
pub(crate) fn run<'m>(
    new_cx: &NewCx<'_, 'm>,
    doubt: &dyn Fn(&Ctx) -> bool,
    assumed: &RefCell<Assumed>,
    recovered: bool,
    generator: Option<&generated::Generator>,
    going_on: Option<&GoingOn<'_, 'm>>,
) -> Result<(Ctx<'m>, Option<DefId>, generated::bind::Bound), Box<script_locals::Checked>> {
    // Function types written without `throws` throw what the closures stored into them throw
    // (`throws::fn_types`): check again while those sets grow.
    let mut seeds = throws::FnTypeSeeds::default();
    // Unions of interfaces made views of (`union_views`): their uses are checked again with
    // arms for the view.
    let mut views = union_views::Families::default();
    let mut view_rounds = 0;
    let (mut cx, mut entry) = new_cx("round: first", true, &seeds, false, &views);
    let (mut first, mut kept_first) = (None, false);
    // A check with sharing may grow the sets too: the checks after it share as well.
    let (mut rounds, mut held) = (0, true);
    // The round that takes views of objects found too late, once taken (`late_views_round`).
    let mut late_views = false;
    // What the first check with errors reported, and what the ones after it are to assume.
    let mut before_kept = None;
    // Why the errors of calls through `any` were not followed everywhere any more, and the first
    // `catch` that takes one (`throws::any_missed`).
    let mut missed = None;
    // Where the inference hit its limit with the errors of proxies' traps, which are off since.
    let mut at_limit = None;
    let mut retries = body::kept_literals::retries::Retries::default();
    let generated = 'check: loop {
        loop {
            // A refused demand throws the check away (`Ctx::load_refused`): no more rounds.
            if cx.load_refused() {
                return Err(Box::new(((None, cx.diags), Default::default())));
            }
            // The check stopped once it was collected: it knows the types of fields without one now.
            if let Some(found) = crate::field_inference::next(&mut cx) {
                assumed.borrow_mut().field_types = found;
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: field types", held, &seeds, last, &views);
                continue;
            }
            // Views of new families (`union_views`) are checked again together with the growth of
            // the throws sets, in one round.
            let grown_views = cx.union_views_grown().filter(|_| view_rounds < VIEW_ROUNDS);
            let grown_seeds = cx.fn_sites.grown();
            // Views of objects turned on once the bodies were checked: assumed from the next
            // round on, whatever starts it (`Ctx::views_changed`). Refused by a
            // round that expected them: the check starts over, with nothing those rounds
            // assumed.
            let object_views =
                timings::pass("views", || cx.views_changed(&mut assumed.borrow_mut()));
            if object_views && assumed.borrow().no_views {
                *assumed.borrow_mut() = Assumed::without_views();
                (seeds, views) = Default::default();
                (view_rounds, rounds, held) = (0, 0, true);
                (first, kept_first) = (None, false);
                (cx, entry) = new_cx("round: no views", held, &seeds, false, &views);
                continue;
            }
            if grown_views.is_some() || grown_seeds.is_some() {
                let only_seeds = grown_views.is_none();
                if let Some(g) = grown_views {
                    view_rounds += 1;
                    views = g;
                }
                if let Some(g) = grown_seeds {
                    rounds += 1;
                    seeds = g;
                }
                // Until they grow no more, from the last whole round: one more has the result.
                if let (Some(g), true) = (going_on, only_seeds && !object_views) {
                    drop(cx);
                    while rounds < FN_SITE_ROUNDS {
                        let Some(more) = go_on(g, &seeds, &views, held) else {
                            break;
                        };
                        rounds += 1;
                        seeds = more;
                    }
                }
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx(GROWN, held, &seeds, last, &views);
            } else if held && retry_sharing(&cx) {
                held = false;
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: sharing retry", false, &seeds, last, &views);
            } else if crate::freezable::grown(&mut cx, &mut assumed.borrow_mut().frozen) {
                // Types whose values may be frozen at run time, known once every body was
                // checked (`crate::freezable`): their writes are checked against the mark.
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: freezable types", held, &seeds, last, &views);
            } else if crate::object_copies::record_views::grown(
                &mut cx,
                &mut assumed.borrow_mut().record_views,
            ) {
                // Records passed as records of a wider value type, whose copy a write or an
                // identity test may tell from them: views of them from the next round on.
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: record views", held, &seeds, last, &views);
            } else if error_count(&cx) == 0
                && left_out::grown(&mut cx, &mut assumed.borrow_mut().left_out)
            {
                // Object literals that lost a field of a spread, which the program could see.
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: left out fields", held, &seeds, last, &views);
            } else if object_views {
                late_views = late_views_round(late_views);
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: views known too late", held, &seeds, last, &views);
            } else if never_made_grown(&mut cx, &mut assumed.borrow_mut()) {
                // An interface an `in` took as never made was made (`crate::never_made`).
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: made interfaces", held, &seeds, last, &views);
            } else if body::literal_unions::grown(&mut cx, &mut assumed.borrow_mut().literal_unions)
            {
                // A union a field was refused in is one a function was found to return later.
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: returned objects", held, &seeds, last, &views);
            } else if error_count(&cx) == 0
                && body::lazy_std::too_late(&mut cx, &mut assumed.borrow_mut())
            {
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: known too late", held, &seeds, last, &views);
            } else {
                break;
            }
        }
        union_views::finish(&mut cx);
        // Conversions made since the last call (`analysis::analyze_after_phase`), which reported
        // its own errors.
        if error_count(&cx) == 0 {
            cx.upcast_writes();
        }
        // What these passes and the rounds reported, as after the first check.
        let doubted = "round: doubted throws variables";
        // A typed proxy's field reads throwing first: their errors are never a compile error,
        // and turning them off keeps calls through `any` throwing what they throw, which a
        // `catch` around one needs (a callback's error from `p["map"](cb)`); only errors left
        // without them turn those calls off.
        let off = give_up(&mut cx, &mut missed, &mut at_limit);
        if let Some(s) = off {
            (first, kept_first) = (None, false);
            (seeds, rounds, held) = (s, 0, true);
            (cx, entry) = new_cx("round: without any_calls", held, &seeds, false, &views);
            continue 'check;
        }
        // A view of a union made from an `any` has uses that don't compile: without them the object
        // is refused where it converts (`union_views`), and the program compiles.
        if error_count(&cx) > 0 {
            if let Some(v) = cx.without_views_from_any() {
                (seeds, views) = (Default::default(), v);
                (view_rounds, rounds, held) = (0, 0, true);
                (first, kept_first) = (None, false);
                (cx, entry) = new_cx("round: no views from any", held, &seeds, false, &views);
                continue 'check;
            }
        }
        // With the types of their own of literals that lost a field, or without them again.
        if left_out::retry(&mut cx, &mut assumed.borrow_mut().left_out) {
            (seeds, views) = Default::default();
            (view_rounds, rounds, held) = (0, 0, true);
            (first, kept_first) = (None, false);
            (cx, entry) = new_cx("round: left out fields", held, &seeds, false, &views);
            continue 'check;
        }
        if let Some((f, e)) = first.take().filter(|(f, _)| throws::adds_errors(f, &cx)) {
            (cx, entry, kept_first) = (f, e, true);
        } else if let Some(s) = cx.checked_again(doubt(&cx) && !kept_first) {
            seeds = s;
            let (c, e) = new_cx(doubted, held, &seeds, rounds == FN_SITE_ROUNDS, &views);
            first = Some((
                std::mem::replace(&mut cx, c),
                std::mem::replace(&mut entry, e),
            ));
            continue 'check;
        }
        if recovered || cx.diags.iter().any(|d| d.is_error()) {
            // Checked again with what some error asks for, whose errors are reported only when
            // the first check had them too (`crate::body::kept_literals`).
            let next = retries.next(&mut cx);
            before_kept = Some(match before_kept.take() {
                Some((before, refused)) => {
                    let diags = std::mem::take(&mut cx.diags);
                    (crate::body::kept_literals::reported(before, diags), refused)
                }
                None => {
                    let refused = script_locals::refused(&cx, cx.root);
                    (std::mem::take(&mut cx.diags), refused)
                }
            });
            if let Some((round, kept)) = next {
                assumed.borrow_mut().kept_literals = kept;
                (first, kept_first) = (None, false);
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx(round, held, &seeds, last, &views);
                continue 'check;
            }
            let (diags, refused) = before_kept.unwrap_or_default();
            return Err(Box::new(((None, diags), refused)));
        }
        if let Some(out) = generating::stopped(generator) {
            return Err(Box::new(((out, cx.diags), Default::default())));
        }
        // std's unit binds no instance: the app's stage does (`crate::units`).
        let generated = match cx.units_stage == crate::units::Stage::Std {
            true => Ok(Default::default()),
            false => timings::pass("generated::instances", || generated::instances(&mut cx)),
        };
        let generated = match generated {
            Ok(bound) => bound,
            Err(demand) => {
                return Err(Box::new((
                    (Some(Checked::Demand(demand)), cx.diags),
                    Default::default(),
                )))
            }
        };
        let off = give_up(&mut cx, &mut missed, &mut at_limit);
        if let Some(s) = off {
            (first, kept_first) = (None, false);
            (seeds, rounds, held) = (s, 0, true);
            (cx, entry) = new_cx("round: without any_calls", held, &seeds, false, &views);
            continue 'check;
        }
        if let Some(s) = cx.checked_again(doubt(&cx) && !kept_first) {
            seeds = s;
            (cx, entry) = new_cx(doubted, held, &seeds, rounds == FN_SITE_ROUNDS, &views);
            continue 'check;
        }
        if cx.diags.iter().any(|d| d.is_error()) {
            let (diags, refused) = match before_kept {
                Some((d, refused)) => (crate::body::kept_literals::reported(d, cx.diags), refused),
                None => (cx.diags, Default::default()),
            };
            return Err(Box::new(((None, diags), refused)));
        }
        break generated;
    };
    let missed = missed.and_then(|m| cx.still_missed(m));
    let missed = missed.or_else(|| cx.missed_by_clause());
    if let Some(w) = missed.or(at_limit) {
        cx.diags.push(w);
    }
    Ok((cx, entry, generated))
}

/// A round that goes on from the last whole one with `seeds` ([`going_on`]): the sets it found to
/// grow, `None` when they don't or when it takes a whole round.
fn go_on(
    g: &GoingOn,
    seeds: &throws::FnTypeSeeds,
    views: &union_views::Families,
    held: bool,
) -> Option<throws::FnTypeSeeds> {
    let kept = g.kept.borrow();
    let kept = kept.as_ref().filter(|k| k.serves(seeds))?;
    timings::pass("round: going on", || {
        let fresh = timings::pass("going on: collect", || {
            (g.collect)(seeds, views, held, kept.types())
        });
        let mut cx = timings::pass("going on: bodies", || kept.go_on(fresh))?;
        timings::pass("going on: passes", || crate::analysis::analyze_after_bodies(&mut cx));
        let g = cx.fn_sites.grown();
        eprintln!("PROBE going on: {}", if g.is_some() { "grew" } else { "settled" });
        g
    })
}

/// The seeds to start over with when this check followed errors that are never a compile error (a
/// proxy's traps', then those of calls through `any`) and has errors; first noting which `catch`
/// misses them from then on.
fn give_up(
    cx: &mut Ctx,
    missed: &mut Option<throws::any_missed::Missed>,
    at_limit: &mut Option<velt_common::Diagnostic>,
) -> Option<throws::FnTypeSeeds> {
    if let Some(s) = cx.without_proxy_fields() {
        *at_limit = at_limit.take().or_else(|| cx.missed_at_limit());
        return Some(s);
    }
    let s = cx.without_any_calls()?;
    *missed = missed.take().or_else(|| cx.missed_catch());
    Some(s)
}

/// The round that takes views of objects found too late (`Ctx::views_changed`): one per check,
/// since every round after it assumes them (`Ctx::assume_views`). A second means a round didn't
/// take them, and each round would find them again without end, growing as it goes: an internal
/// error instead.
fn late_views_round(taken: bool) -> bool {
    assert!(
        !taken,
        "ICE: views of objects found too late a second time: a round didn't take them \
         (`Ctx::assume_views`)"
    );
    true
}

/// Starts a round with what the rounds before found, also one of the app's stage, which starts
/// from std's unit.
pub(crate) fn assume(cx: &mut Ctx, a: &Assumed) {
    cx.assume_views(a);
    crate::freezable::assume(cx, &a.frozen);
    crate::object_copies::record_views::assume(cx, &a.record_views);
    left_out::assume(cx, &a.left_out);
    crate::never_made::assume(cx, &a.made_ifaces, a.made_off);
    body::kept_literals::assume(cx, &a.kept_literals);
    body::literal_unions::assume(cx, &a.literal_unions);
    crate::field_inference::assume(cx, &a.field_types);
}

/// [`crate::never_made::grown`] with the rounds' record of it.
fn never_made_grown(cx: &mut Ctx, a: &mut Assumed) -> bool {
    let Assumed {
        made_ifaces,
        made_rounds,
        made_off,
        ..
    } = a;
    crate::never_made::grown(cx, made_ifaces, made_rounds, made_off)
}

#[cfg(test)]
mod tests {
    use super::late_views_round;

    #[test]
    fn the_first_late_views_round_is_taken() {
        assert!(late_views_round(false));
    }

    #[test]
    #[should_panic(expected = "ICE: views of objects found too late a second time")]
    fn a_second_late_views_round_is_an_internal_error() {
        late_views_round(true);
    }
}
