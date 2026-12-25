//! The rounds of a check: the whole check runs again while what one round found changes what
//! the program is checked with (`whole_check.rs` `check_timed`): grown error sets of function types
//! (`throws::fn_types`), new families of union views (`union_views`), the sharing retry, std
//! bodies known too late (`body::lazy_std`), and doubted error-set variables (`FnSites`).
//! Factored out so a check by units (`crate::units`) can run the rounds of one unit.

use std::cell::RefCell;

use velt_common::{Diagnostic, Span};

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::object_copies::left_out;
use crate::ownership::{MUST_STAY, RUNS_ELSEWHERE};
use crate::{
    body, error_count, generated, generating, retry_sharing, script_locals, throws, timings,
    union_views, Checked,
};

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

/// What the rounds of a check give: see [`run`].
type Rounds<'m> =
    Result<(Ctx<'m>, Option<DefId>, generated::bind::Bound), Box<script_locals::Checked>>;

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

/// The rounds of a check, each started by `new_cx`, until none finds more: the last round's
/// context, entry and bound generated code, or the check's result when it stops early (errors,
/// a generator that stopped, a demand for generated code).
pub(crate) fn run<'m>(
    new_cx: &NewCx<'_, 'm>,
    doubt: &dyn Fn(&Ctx) -> bool,
    assumed: &RefCell<Assumed>,
    recovered: bool,
    generator: Option<&generated::Generator>,
) -> Rounds<'m> {
    let run = run_from(new_cx, doubt, assumed, recovered, generator, None);
    run.expect("ICE: only a check with everything off ends early")
}

/// Why there is another round: [`late_facts`].
struct Late {
    why: &'static str,
    /// The round may accept what this one refused.
    mends: bool,
}

/// Is each of [`late_facts`] to get a round of its own (`VELT_LATE_ALONE=1`)? For the test that the
/// program comes out the same (velt's tests/late_facts.rs).
fn alone() -> bool {
    std::env::var_os("VELT_LATE_ALONE").is_some_and(|v| v == "1")
}

/// What a round whose sets are settled found that the next is to assume, all of it at once, as
/// each round after the sets are settled runs every pass: why there is another round, the first of
/// them. `object_views`: views of objects were found (`Ctx::views_changed`);
/// `deleted`: names of properties that may be deleted (`Ctx::deleted_grown`).
///
/// Each only adds to what is assumed, and none takes away what another found: the round after them
/// has found all of it, in whatever order ([`alone`]).
fn late_facts(
    cx: &mut Ctx,
    (object_views, deleted): (bool, bool),
    late_views: &mut u32,
    a: &mut Assumed,
) -> Option<Late> {
    let no_errors = error_count(cx) == 0;
    let mut late: Option<Late> = None;
    for fact in Fact::ALL {
        let (why, mends) = fact.round();
        if late.is_some() && alone() {
            break;
        }
        let found = match fact {
            Fact::Frozen => crate::freezable::grown(cx, &mut a.frozen),
            Fact::Records => crate::object_copies::record_views::grown(cx, &mut a.record_views),
            Fact::LeftOut => no_errors && left_out::grown(cx, &mut a.left_out),
            Fact::Views => {
                if object_views && late.is_none() {
                    *late_views = late_views_round(*late_views);
                }
                object_views
            }
            // They still would after the others: more types that may be frozen make fewer views,
            // and records' views are of no object types.
            Fact::Deleted => deleted,
            Fact::Fills => !object_views && cx.fills_stopped(a),
            Fact::Made => never_made_grown(cx, a),
            Fact::Returned => body::literal_unions::grown(cx, &mut a.literal_unions),
            Fact::Refusals => no_errors && cx.record_views_late(a),
            Fact::Code => no_errors && body::lazy_std::too_late(cx, a),
        };
        if found {
            let mended = late.as_ref().is_some_and(|l| l.mends);
            let why = late.map_or(why, |l| l.why);
            let mends = mended || mends;
            late = Some(Late { why, mends });
        }
    }
    late
}

/// What [`late_facts`] asks for.
#[derive(Clone, Copy)]
enum Fact {
    /// Types whose values may be frozen at run time, known once every body was checked
    /// (`crate::freezable`): their writes are checked against the mark.
    Frozen,
    /// Records passed as records of a wider value type, whose copy a write or an identity test may
    /// tell from them: views of them from the next round on.
    Records,
    /// Object literals that lost a field of a spread, which the program could see.
    LeftOut,
    /// Views of objects turned on once the bodies were checked.
    Views,
    /// Properties that may be deleted, by name (`crate::deleted_props`).
    Deleted,
    /// Conversions of an object with more fields, which can't be views and would lose a write as
    /// copies: they stop, without the member slots only they needed.
    Fills,
    /// An interface an `in` took as never made was made (`crate::never_made`).
    Made,
    /// A union a field was refused in is one a function was found to return later.
    Returned,
    /// A record may be a view of an object after all, whose refusals weren't counted.
    Refusals,
    /// Code of std the program was found to need (`body::lazy_std::too_late`).
    Code,
}

impl Fact {
    const ALL: [Fact; 10] = [
        Fact::Frozen,
        Fact::Records,
        Fact::LeftOut,
        Fact::Views,
        Fact::Deleted,
        Fact::Fills,
        Fact::Made,
        Fact::Returned,
        Fact::Refusals,
        Fact::Code,
    ];

    /// The name of the round it starts, and whether that round may accept what this one refused.
    fn round(self) -> (&'static str, bool) {
        match self {
            Fact::Frozen => ("round: freezable types", false),
            Fact::Records => ("round: record views", false),
            Fact::LeftOut => ("round: left out fields", false),
            Fact::Views => ("round: views known too late", true),
            Fact::Deleted => ("round: deleted properties", true),
            Fact::Fills => ("round: stopped fills", false),
            Fact::Made => ("round: made interfaces", true),
            Fact::Returned => ("round: returned objects", true),
            Fact::Refusals => ("round: record refusals", false),
            Fact::Code => ("round: known too late", false),
        }
    }
}

/// The rounds of [`run`], or with `all_off` those of a check in which everything a check with
/// errors is started over without is off from the first round: for the errors given, which may
/// last ([`lasting_errors`]). `None` when none does: it ends there, and says nothing about the
/// program.
fn run_from<'m>(
    new_cx: &NewCx<'_, 'm>,
    doubt: &dyn Fn(&Ctx) -> bool,
    assumed: &RefCell<Assumed>,
    recovered: bool,
    generator: Option<&generated::Generator>,
    all_off: Option<&[Error]>,
) -> Option<Rounds<'m>> {
    // Function types written without `throws` throw what the closures stored into them throw
    // (`throws::fn_types`): check again while those sets grow.
    let off = all_off.is_some();
    assumed.borrow_mut().no_fn_keeps |= off;
    let mut seeds = first_seeds(off);
    // Unions of interfaces made views of (`union_views`): their uses are checked again with
    // arms for the view.
    let mut views = first_views(off);
    // What was given up last, which a check with strict `catch`es starts from: each step only ever
    // gives up more, so the rounds end.
    let mut given_up = (seeds.clone(), views.clone());
    let mut view_rounds = 0;
    let (mut cx, mut entry) = new_cx("round: first", true, &seeds, false, &views);
    let (mut first, mut kept_first) = (None, false);
    // A check with sharing may grow the sets too: the checks after it share as well.
    let (mut rounds, mut held) = (0, true);
    // The round that takes views of objects found too late, once taken (`late_views_round`).
    let mut late_views = 0;
    // What the first check with errors reported, and what the ones after it are to assume.
    let mut before_kept = None;
    // Why the errors of calls through `any` were not followed everywhere any more, and the first
    // `catch` that takes one (`throws::any_missed`).
    let mut missed = None;
    // Where the inference hit its limit with the errors of proxies' traps, which are off since.
    let mut at_limit = None;
    // What the first round started with, and the errors it reported, until they are looked at.
    let start = assumed.borrow().clone();
    let mut early = None;
    // The error sets of a check without errors in which calls through `any` throw nothing. When
    // the ones after it, in which some throw, all have errors, it is made again: from these.
    let mut settled_sets = None;
    let mut any_first = AnyFirst::default();
    let mut retries = body::kept_literals::retries::Retries::default();
    let mut asked_first = AskedFirst::default();
    let generated = 'check: loop {
        loop {
            // A refused demand throws the check away (`Ctx::load_refused`): no more rounds.
            if cx.load_refused() {
                return Some(Err(Box::new(((None, cx.diags), Default::default()))));
            }
            // The check stopped once it was collected: it knows the types of fields without one now.
            if let Some(found) = crate::field_inference::next(&mut cx) {
                assumed.borrow_mut().field_types = found;
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: field types", held, &seeds, last, &views);
                continue;
            }
            // A literal with accessors where data is expected: checked again as a view.
            if cx.literal_views_asked(&mut assumed.borrow_mut()) {
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: literals with accessors", held, &seeds, last, &views);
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
            // The names of properties that may be deleted: assumed from the next round on too.
            let deleted = cx.deleted_grown(&mut assumed.borrow_mut());
            if object_views && assumed.borrow().no_views {
                let literal_views = assumed.borrow().literal_views;
                *assumed.borrow_mut() = Assumed::without_views();
                assumed.borrow_mut().literal_views = literal_views;
                (seeds, views, settled_sets) = (first_seeds(off), first_views(off), None);
                (view_rounds, rounds, held) = (0, 0, true);
                (first, kept_first) = (None, false);
                (missed, at_limit) = (None, None);
                (cx, entry) = new_cx("round: no views", held, &seeds, false, &views);
                continue;
            }
            let early = early.get_or_insert_with(|| cx.body_errors.clone());
            let settled = grown_views.is_none() && grown_seeds.is_none() && !object_views;
            match all_off {
                None if settled && !early.is_empty() && !cx.only_settled_errors() => {
                    let lasting = lasting_errors(&cx, std::mem::take(early));
                    if !lasting.is_empty() {
                        let kept = assumed.replace(start.clone());
                        let off = Some(lasting.as_slice());
                        let run = run_from(new_cx, doubt, assumed, recovered, generator, off);
                        match run {
                            Some(Err(s)) if have(&errors_of(&s.0 .1), &lasting) => {
                                return Some(Err(s));
                            }
                            _ => drop(assumed.replace(kept)),
                        }
                    }
                }
                Some(lasting) if settled && !have(&cx.body_errors, lasting) => return None,
                _ => {}
            }
            if grown_views.is_some() || grown_seeds.is_some() {
                let sets = grown_seeds.is_some();
                if let Some(g) = grown_views {
                    view_rounds += 1;
                    views = g;
                }
                if let Some(g) = grown_seeds {
                    rounds += 1;
                    seeds = g;
                }
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx(timings::grown_round(sets), held, &seeds, last, &views);
            } else if starts_over(&cx, &assumed.borrow())
                && !(object_views && !lasting_errors(&cx, early.clone()).is_empty())
            {
                // What the steps below would each check the program again for is only noted: the
                // check that starts over begins with it. (Not with an error of the first round that
                // may last, which the next round decides above, once it has the views.)
                timings::mark("mark: started over with the ladder's later steps left out");
                note_late(&mut cx, &mut assumed.borrow_mut());
                break;
            } else if held && retry_sharing(&cx) {
                held = false;
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx("round: sharing retry", false, &seeds, last, &views);
            } else {
                let found = late_facts(
                    &mut cx,
                    (object_views, deleted),
                    &mut late_views,
                    &mut assumed.borrow_mut(),
                );
                // What takes no error away starts no round of a check that has errors and is
                // started over for them (`give_up`), with what was found.
                let again = |f: &Late| f.mends || !cx.starts_over_with_errors();
                let Some(Late { why, .. }) = found.filter(again) else {
                    break;
                };
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx(why, held, &seeds, last, &views);
            }
        }
        union_views::finish(&mut cx);
        // Conversions made since the last call (`analysis::analyze_after_phase`), which reported
        // its own errors.
        if error_count(&cx) == 0 {
            cx.upcast_writes();
        }
        // Errors that are the same in every round: reported from this one.
        if !recovered && first.is_none() && before_kept.is_none() && cx.only_settled_errors() {
            let refused = script_locals::refused(&cx, cx.root);
            return Some(Err(Box::new(((None, cx.diags), refused))));
        }
        // Without the constants kept in the module state for a function that is a part of them.
        if crate::kept_consts::retry(&cx, &mut assumed.borrow_mut().no_fn_keeps) {
            (seeds, views, settled_sets) = (first_seeds(off), first_views(off), None);
            (view_rounds, rounds, held) = (0, 0, true);
            (first, kept_first) = (None, false);
            (cx, entry) = new_cx("round: no kept functions", held, &seeds, false, &views);
            continue 'check;
        }
        // With the literal types that all of its errors ask for, before anything is given up for
        // them; without them again when errors are left.
        if !recovered && all_off.is_none() && before_kept.is_none() && error_count(&cx) > 0 {
            match std::mem::take(&mut asked_first) {
                AskedFirst::No if gives_up(&cx) => {
                    if let Some((round, kept)) = body::kept_literals::retries::asked_first(&mut cx)
                    {
                        let before = (
                            seeds.clone(),
                            views.clone(),
                            rounds,
                            assumed.borrow().clone(),
                        );
                        asked_first = AskedFirst::Trying(Box::new(before));
                        assumed.borrow_mut().kept_literals = kept;
                        (first, kept_first) = (None, false);
                        let last = rounds == FN_SITE_ROUNDS;
                        (cx, entry) = new_cx(round, held, &seeds, last, &views);
                        continue 'check;
                    }
                }
                AskedFirst::Trying(before) => {
                    let a;
                    (seeds, views, rounds, a) = *before;
                    assumed.replace(a);
                    (first, kept_first) = (None, false);
                    asked_first = AskedFirst::Failed;
                    let last = rounds == FN_SITE_ROUNDS;
                    (cx, entry) = new_cx("round: literals not kept", held, &seeds, last, &views);
                    continue 'check;
                }
                other => asked_first = other,
            }
        }
        // With the `catch`es that took a check's error as written given it by the strict rule
        // alone: first, as each step below gives up errors that a `catch` could take. After them
        // when none of those `catch`es has to do with an error.
        let mends = body::expr::catch_as_written::may_mend(&cx);
        if mends
            && body::expr::catch_as_written::retry(&cx, &mut assumed.borrow_mut().strict_catches)
        {
            // What the checks before gave up stays so: their errors would only be found again.
            (seeds, views) = given_up.clone();
            (view_rounds, rounds, held) = (0, 0, true);
            (first, kept_first) = (None, false);
            (cx, entry) = new_cx("round: strict catches", held, &seeds, false, &views);
            continue 'check;
        }
        // What these passes and the rounds reported, as after the first check.
        let doubted = "round: doubted throws variables";
        // A typed proxy's field reads throwing first: their errors are never a compile error,
        // and turning them off keeps calls through `any` throwing what they throw, which a
        // `catch` around one needs (a callback's error from `p["map"](cb)`); only errors left
        // without them turn those calls off.
        let off = give_up(
            &mut cx,
            &mut missed,
            &mut at_limit,
            &mut settled_sets,
            &mut any_first,
        );
        if let Some(s) = off {
            (first, kept_first) = (None, false);
            (seeds, rounds, held) = (s, 0, true);
            // The `catch`es as written again, whose strict rule didn't help: this may. Errors left
            // after it bring the strict rule back, beside what is given up here.
            assumed.borrow_mut().strict_catches = false;
            given_up = (seeds.clone(), views.clone());
            timings::started_over_for(&cx.diags);
            (cx, entry) = new_cx("round: without any_calls", held, &seeds, false, &views);
            continue 'check;
        }
        // A view of a union made from an `any` has uses that don't compile: without them the object
        // is refused where it converts (`union_views`), and the program compiles.
        if error_count(&cx) > 0 {
            if let Some(v) = cx.without_views_from_any() {
                (seeds, views, settled_sets) = (Default::default(), v, None);
                assumed.borrow_mut().strict_catches = false;
                given_up = (seeds.clone(), views.clone());
                (view_rounds, rounds, held) = (0, 0, true);
                (first, kept_first) = (None, false);
                (cx, entry) = new_cx("round: no views from any", held, &seeds, false, &views);
                continue 'check;
            }
        }
        // With the types of their own of literals that lost a field, or without them again.
        if left_out::retry(&mut cx, &mut assumed.borrow_mut().left_out) {
            (seeds, views, settled_sets) = Default::default();
            assumed.borrow_mut().strict_catches = false;
            given_up = Default::default();
            (view_rounds, rounds, held) = (0, 0, true);
            (first, kept_first) = (None, false);
            (cx, entry) = new_cx("round: left out fields", held, &seeds, false, &views);
            continue 'check;
        }
        // Errors are left with all of that given up: as if it had come first.
        if body::expr::catch_as_written::retry(&cx, &mut assumed.borrow_mut().strict_catches) {
            (seeds, views, settled_sets) = (
                first_seeds(all_off.is_some()),
                first_views(all_off.is_some()),
                None,
            );
            (missed, at_limit) = (None, None);
            (view_rounds, rounds, held) = (0, 0, true);
            (first, kept_first) = (None, false);
            (cx, entry) = new_cx("round: strict catches", held, &seeds, false, &views);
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
                let mut a = assumed.borrow_mut();
                a.field_types.left_out(&kept.left_out);
                a.kept_literals = kept;
                drop(a);
                (first, kept_first) = (None, false);
                let last = rounds == FN_SITE_ROUNDS;
                (cx, entry) = new_cx(round, held, &seeds, last, &views);
                continue 'check;
            }
            let (diags, refused) = before_kept.unwrap_or_default();
            return Some(Err(Box::new(((None, diags), refused))));
        }
        if let Some(out) = generating::stopped(generator) {
            return Some(Err(Box::new(((out, cx.diags), Default::default()))));
        }
        // std's unit binds no instance: the app's stage does (`crate::units`).
        let generated = match cx.units_stage == crate::units::Stage::Std {
            true => Ok(Default::default()),
            false => timings::pass("generated::instances", || generated::instances(&mut cx)),
        };
        let generated = match generated {
            Ok(bound) => bound,
            Err(demand) => {
                return Some(Err(Box::new((
                    (Some(Checked::Demand(demand)), cx.diags),
                    Default::default(),
                ))))
            }
        };
        let off = give_up(
            &mut cx,
            &mut missed,
            &mut at_limit,
            &mut settled_sets,
            &mut any_first,
        );
        if let Some(s) = off {
            (first, kept_first) = (None, false);
            (seeds, rounds, held) = (s, 0, true);
            timings::started_over_for(&cx.diags);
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
            return Some(Err(Box::new(((None, diags), refused))));
        }
        break generated;
    };
    let missed = missed.and_then(|m| cx.still_missed(m));
    let missed = missed.or_else(|| cx.missed_by_clause());
    if let Some(w) = missed.or(at_limit) {
        cx.for_reload.rounds_warned = true;
        cx.diags.push(w);
    }
    Some(Ok((cx, entry, generated)))
}

/// What [`run`] would make another round for after the check of `cx`, which has no error and began
/// with `a`, or a warning it would add: a reload from a kept check makes one round alone
/// (`crate::kept_reload`). The questions of [`run`]'s loop, each of which also leaves in `cx` what
/// the program is built from ([`Ctx::views_changed`] the views it may make).
pub(crate) fn unfinished(cx: &mut Ctx, a: &mut Assumed) -> Option<&'static str> {
    if cx.literal_views_asked(a) {
        return Some("literals with accessors");
    }
    if cx.views_changed(a) {
        return Some("other views of objects");
    }
    if cx.deleted_grown(a) {
        return Some("deleted properties");
    }
    if cx.union_views_grown().is_some() || cx.fn_sites.grown().is_some() {
        return Some("another round");
    }
    if cx.held_borrows && retry_sharing(cx) {
        return Some("the sharing retry");
    }
    if crate::freezable::grown(cx, &mut a.frozen) {
        return Some("freezable types");
    }
    if crate::object_copies::record_views::grown(cx, &mut a.record_views) {
        return Some("record views");
    }
    if left_out::grown(cx, &mut a.left_out) {
        return Some("left out fields");
    }
    if cx.fills_stopped(a) {
        return Some("stopped fills");
    }
    if never_made_grown(cx, a) {
        return Some("made interfaces");
    }
    if body::literal_unions::grown(cx, &mut a.literal_unions) {
        return Some("returned objects");
    }
    if cx.record_views_late(a) {
        return Some("a view of an object as a record");
    }
    if body::lazy_std::too_late(cx, a) {
        return Some("std it now needs");
    }
    if cx.without_proxy_fields().is_some() || cx.without_any_calls().is_some() {
        return Some("errors to follow no more");
    }
    let warning = cx.missed_by_clause();
    warning.map(|_| "a warning of its rounds")
}

/// Whether the errors of calls through `any` are turned off before those of proxies' traps
/// ([`give_up`]). They are for errors about what crosses to another thread, which an `any` that may
/// be thrown there is behind: a value of any type. When they are gone then, proxies have nothing to do
/// with them, and the up to three checks without more and more of their errors are not made. When
/// they are not, those are made as for other errors.
#[derive(Default)]
enum AnyFirst {
    #[default]
    No,
    /// Turned off first: what to start over with if errors are left.
    Trying(Box<throws::FnTypeSeeds>),
    /// No error was left.
    Gone,
    Failed,
}

impl AnyFirst {
    /// Looks at the errors of the check that ended in `cx`.
    fn look(&mut self, cx: &Ctx) {
        match self {
            AnyFirst::No if cx.any_calls_tell() && of_threads(&cx.diags) => {
                if let Some(s) = cx.without_proxy_fields() {
                    *self = AnyFirst::Trying(Box::new(s));
                }
            }
            AnyFirst::Trying(_) if error_count(cx) == 0 => *self = AnyFirst::Gone,
            _ => {}
        }
    }

    /// Errors were left with the calls through `any` off: the seeds that turn proxies' off instead.
    fn failed(&mut self, cx: &Ctx) -> Option<throws::FnTypeSeeds> {
        match std::mem::replace(self, AnyFirst::Failed) {
            AnyFirst::Trying(s) if error_count(cx) > 0 => Some(*s),
            AnyFirst::Gone => cx.without_proxy_fields(),
            _ => None,
        }
    }
}

/// Are the errors among `diags`, one or more, all about what crosses to another thread?
fn of_threads(diags: &[Diagnostic]) -> bool {
    let about = |d: &Diagnostic| {
        [MUST_STAY, RUNS_ELSEWHERE]
            .iter()
            .any(|a| d.message.contains(a))
    };
    let mut errors = diags.iter().filter(|d| d.is_error()).peekable();
    errors.peek().is_some() && errors.all(about)
}

/// Whether a check was made with the literal types all errors asked for before anything was given up
/// for them (`retries::asked_first`).
#[derive(Default)]
enum AskedFirst {
    #[default]
    No,
    /// It was, and this is what the check before it had: goes on from there if errors are left.
    Trying(Box<(throws::FnTypeSeeds, union_views::Families, usize, Assumed)>),
    Failed,
}

/// Has a check with errors something to start over without ([`give_up`])?
fn gives_up(cx: &Ctx) -> bool {
    cx.without_proxy_fields().is_some()
        || cx.without_any_calls().is_some()
        || cx.without_views_from_any().is_some()
}

/// Is a check whose error sets stand still sure to be started over: does it have an error of what
/// is thrown (`throws::infer_all`), for which a step after the ladder gives something up? What
/// that step reads, the ladder's other steps don't change: they tell more values apart, and
/// no less is thrown for it.
fn starts_over(cx: &Ctx, a: &Assumed) -> bool {
    let mut strict = a.strict_catches;
    cx.throws_errors > 0
        && (body::expr::catch_as_written::retry(cx, &mut strict)
            || cx.without_proxy_fields().is_some()
            || cx.without_any_calls().is_some())
}

/// Notes in `a` what this round found that the next is to begin with, of every step of the ladder
/// that asks nothing of the rounds before it.
fn note_late(cx: &mut Ctx, a: &mut Assumed) {
    crate::freezable::grown(cx, &mut a.frozen);
    crate::object_copies::record_views::grown(cx, &mut a.record_views);
    body::literal_unions::grown(cx, &mut a.literal_unions);
}

/// The seeds to start over with when this check followed errors that are never a compile error (a
/// proxy's traps', then those of calls through `any`) and has errors; first noting which `catch`
/// misses them from then on. `settled`: the sets of the check with calls through `any` off
/// everywhere, once there was one.
fn give_up(
    cx: &mut Ctx,
    missed: &mut Option<throws::any_missed::Missed>,
    at_limit: &mut Option<velt_common::Diagnostic>,
    settled: &mut Option<throws::FnTypeSeeds>,
    any_first: &mut AnyFirst,
) -> Option<throws::FnTypeSeeds> {
    any_first.look(cx);
    if matches!(any_first, AnyFirst::No | AnyFirst::Failed) {
        if let Some(s) = cx.without_proxy_fields() {
            *at_limit = at_limit.take().or_else(|| cx.missed_at_limit());
            return Some(s);
        }
    }
    let Some(s) = cx.without_any_calls() else {
        // Nothing else to turn off: the errors are there without those of calls through `any`.
        let s = any_first.failed(cx)?;
        *at_limit = at_limit.take().or_else(|| cx.missed_at_limit());
        *settled = None;
        return Some(s);
    };
    *missed = missed.take().or_else(|| cx.missed_catch());
    let now = &cx.fn_sites.seeds;
    if now.any_calls_off_everywhere() {
        *settled = Some(now.clone());
    }
    Some((settled.as_ref()).map_or(s.clone(), |sets| s.with_settled(sets)))
}

fn first_seeds(all_off: bool) -> throws::FnTypeSeeds {
    match all_off {
        true => throws::FnTypeSeeds::all_off(),
        false if throws::common::common().anycalls => throws::FnTypeSeeds::any_by_rule(),
        false => Default::default(),
    }
}

fn first_views(all_off: bool) -> union_views::Families {
    match all_off {
        true => union_views::none_from_any(),
        false => Default::default(),
    }
}

/// An error by its place and message.
pub(crate) type Error = (Option<Span>, String);

/// Has `errors` one of `lasting`?
fn have(errors: &[Error], lasting: &[Error]) -> bool {
    lasting.iter().any(|e| errors.contains(e))
}

/// The errors among `diags` that turning things off is not for: those that say nothing about what
/// is thrown, or an `any`. (Only a guess: a check with everything off decides.)
pub(crate) fn plain_errors(diags: &[Diagnostic]) -> Vec<Error> {
    let word = |c: char| !c.is_alphanumeric() && c != '_';
    let about = |text: &String| text.contains("throw") || text.split(word).any(|w| w == "any");
    let plain = |d: &&Diagnostic| !about(&d.message) && !d.notes.iter().any(about);
    errors_in(diags.iter().filter(plain))
}

/// The errors among `diags`, by place and message.
fn errors_of(diags: &[Diagnostic]) -> Vec<Error> {
    errors_in(diags.iter())
}

fn errors_in<'a>(diags: impl Iterator<Item = &'a Diagnostic>) -> Vec<Error> {
    (diags.filter(|d| d.is_error()))
        .map(|d| (d.labels.first().map(|l| l.span), d.message.clone()))
        .collect()
}

/// The errors of `early`, those of the first round, that `cx` reports too, whose error sets have
/// settled, when a check with errors is started over with less of what throws or converts
/// through `any` (`Ctx::without_proxy_fields`, `Ctx::without_any_calls`,
/// `Ctx::without_views_from_any`).
///
/// The sets only grow, from none in the first round to all of them in `cx`, and each check that
/// is started over has sets in between. So one of these errors that is also there with everything
/// off is there in each of those checks, however many they are, and the check with everything off
/// is the last one of them: its errors are the program's.
fn lasting_errors(cx: &Ctx, early: Vec<Error>) -> Vec<Error> {
    let starts_over = cx.fn_sites.proxy_fields_on()
        || cx.any_calls_flagged()
        || cx.without_views_from_any().is_some();
    if !starts_over {
        return vec![];
    }
    let now = &cx.body_errors;
    // A retry (kept literals, `f32`s, left out fields) gives values other types.
    let retried = body::kept_literals::retries::may_ask(cx) || left_out::may_retry(cx);
    (early.into_iter())
        .filter(|e| now.contains(e) && !(retried && of_value_types(&e.1)))
        .collect()
}

/// May the error `message` come from the type of a value? Not one about a name that isn't there
/// or something Velt doesn't have.
fn of_value_types(message: &str) -> bool {
    !message.starts_with("cannot find ") && !message.contains("not supported yet")
}

/// The rounds that take views of objects found too late (`Ctx::views_changed`), `taken` so far:
/// two per check at most, one for the views and one for fields they add to their objects
/// (`Assumed::view_extends`), since every round after them assumes both (`Ctx::assume_views`).
/// A third means a round didn't take them, and each round would find them again without end,
/// growing as it goes: an internal error instead.
fn late_views_round(taken: u32) -> u32 {
    assert!(
        taken < 2,
        "ICE: views of objects found too late a third time: a round didn't take them \
         (`Ctx::assume_views`)"
    );
    taken + 1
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
    body::expr::catch_as_written::assume(cx, a.strict_catches);
    crate::kept_consts::assume(cx, a.no_fn_keeps);
    crate::field_inference::assume(cx, &a.field_types);
    cx.fn_sites.record_views.expect(a.record_refusals);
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
    use velt_common::{Diagnostic, Span};

    use super::{late_views_round, of_threads};
    use crate::ownership::{MUST_STAY, RUNS_ELSEWHERE};

    #[test]
    fn errors_about_threads_are_known_when_they_are_the_only_ones() {
        let error = |text: &str| Diagnostic::error(format!("this {text}"), Span::default());
        let (stay, runs) = (error(MUST_STAY), error(RUNS_ELSEWHERE));
        let other = error("mismatched types");
        assert!(of_threads(&[stay.clone(), runs]));
        assert!(!of_threads(&[stay, other]) && !of_threads(&[]));
    }

    #[test]
    fn the_first_two_late_views_rounds_are_taken() {
        assert_eq!(late_views_round(late_views_round(0)), 2);
    }

    #[test]
    #[should_panic(expected = "ICE: views of objects found too late a third time")]
    fn a_third_late_views_round_is_an_internal_error() {
        late_views_round(2);
    }
}
