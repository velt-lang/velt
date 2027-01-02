//! Views known before a round goes on from its bodies.
//!
//! Which pairs of types are views is decided at the end of a round (`Ctx::views_changed`), as it
//! takes the program's writes, and a round that didn't expect any was followed by one that did. The
//! bodies know the answer already: [`decide`] asks once they are checked, before generated code,
//! ownership and throws, which then see the program as the next round would. Nothing is taken for
//! granted: the end of the round asks again, and refuses the views as it does those of any round
//! that expects them (`Assumed::without_views`).
//!
//! **What the bodies saw.** They were checked with the answer "no views". That is the answer of the
//! next round too, but where one of them asked something that the views change: [`expected`] notes
//! it ([`Early::doubt`]), and the round is made again as before. So is the class of each instance someone
//! asked about whether it may gain a field ([`told_no_field`]): the classes that get one are known here
//! too. In a program that constructs no
//! `Proxy` of its own nearly every use of an `any` asks. One that does is checked for proxies
//! anyway, and hardly anything in it asks.
//!
//! **More than one round.** The question is asked in the first round that gets to it. One after it
//! (the error sets grew) goes on with the answer, again only once its bodies are checked: views
//! expected from its start, before those sets are known, may lead it to other errors, and so to a
//! check that starts over without views (`lang/any_held_promises_forms.velt` took 14 rounds in place
//! of 8, and copied its objects).
//!
//! **Bodies this round doesn't check** leave no doubt here, and need none. Each round checks all of the
//! program's bodies, in a context of its own. A check that keeps itself for `velt dev` asks before the
//! point it keeps (`analysis::analyze`): a reload checks the edited bodies with the answer, as a round
//! that expects the views would, and the others left no doubt. One that finds other views is refused
//! (`rounds::unfinished`). std's bodies
//! from its unit (`crate::units`), and those a table knows (`crate::std_known`), are not checked
//! again in a round that expects views either: it has them as this one does.
//!
//! **Classes found late.** A round that expects views may find one more class whose instances gain a
//! field. The next round would differ for whoever asks about that class: where nobody did in this one, it
//! goes on ([`take_unasked`]).
//!
//! `VELT_VIEWS_ROUND=1` turns all of this off, and `=2` leaves the classes to the end of the round (for the
//! tests, which compare them).

use std::cell::{Cell, RefCell};
use std::panic::Location;

use rustc_hash::FxHashMap;

use super::assumed::{grow, more_than, told};
use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// The answer: are there views, does one of them add a field to its object (`Views::extends`), and to
/// which classes' instances (`Views::added_classes`)?
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Found {
    None,
    Views {
        extends: bool,
        classes: Vec<String>,
        /// The writes that throw (`Views::tests`).
        tests: Vec<String>,
    },
}

/// What this round found out about views before its end.
#[derive(Clone, Default)]
pub(crate) struct Early {
    /// It went on with views.
    taken: bool,
    /// What the question found, in this round or one before it (module docs).
    found: Option<Found>,
    /// The question is asked now, before throws are inferred.
    asking: bool,
    /// While it is: may this accessor throw (`Ctx::accessor_fn_throws`)? Asked for each pair of types that
    /// may be a view, and each time all that the accessor calls would be looked at.
    /// Forgotten once the question is answered: a round later, or once throws are inferred, it may throw
    /// more.
    throwing: FxHashMap<DefId, bool>,
    /// Who asked whether views are expected, and was told no.
    doubt: Cell<Option<&'static str>>,
    /// Who asked whether an object may gain keys through one, and was told no.
    doubt_extends: Cell<Option<&'static str>>,
    /// The classes someone asked about whether an instance may gain a field, and was told no.
    doubt_classes: RefCell<FxHashMap<DefId, &'static Location<'static>>>,
    /// As `doubt_classes`, of an instance of the class or of one that extends it.
    doubt_below: RefCell<FxHashMap<DefId, &'static Location<'static>>>,
    /// Someone asked for all the classes whose instances may gain one.
    doubt_all: Cell<bool>,
}

impl Early {
    /// For the round after the one that found `found`.
    pub(crate) fn after(found: Option<Found>) -> Early {
        Early {
            found,
            ..Early::default()
        }
    }

    pub(crate) fn found(&self) -> Option<Found> {
        self.found.clone()
    }

    /// The question is asked now, before throws are inferred, or no longer.
    pub(super) fn ask_now(&mut self, now: bool) {
        self.asking = now;
        self.throwing.clear();
    }

    /// Whether accessor `f` may throw, where that is known (`throwing`).
    pub(crate) fn throws(&self, f: DefId) -> Option<bool> {
        self.throwing.get(&f).copied()
    }

    pub(crate) fn note_throws(&mut self, f: DefId, may: bool) {
        self.throwing.insert(f, may);
    }

    pub(crate) fn asking(&self) -> bool {
        self.asking
    }
}

/// Does the check of a body expect views (`Views::expected`)? `who` asks, for `VELT_SEMA_TIMINGS`.
pub(crate) fn expected(cx: &Ctx, who: &'static str) -> bool {
    let yes = cx.object_impls.views.expected;
    if !yes && cx.views_early.doubt.get().is_none() {
        cx.views_early.doubt.set(Some(who));
    }
    yes
}

/// May a view add a field to its object (`Views::extends`), as [`expected`]?
pub(crate) fn extends(cx: &Ctx, who: &'static str) -> bool {
    let yes = cx.object_impls.views.extends;
    if !yes && cx.views_early.doubt_extends.get().is_none() {
        cx.views_early.doubt_extends.set(Some(who));
    }
    yes
}

/// The code at `who` asked whether an instance of class `d` may gain a field (`Ctx::may_gain_field`), and
/// is told no: as [`expected`].
pub(crate) fn told_no_field(cx: &Ctx, d: DefId, who: &'static Location<'static>) {
    let mut asked = cx.views_early.doubt_classes.borrow_mut();
    asked.entry(d).or_insert(who);
}

/// [`told_no_field`] of class `d` and every one that extends it (`Ctx::may_be_given_keys`).
pub(crate) fn told_no_field_below(cx: &Ctx, d: DefId, who: &'static Location<'static>) {
    let mut asked = cx.views_early.doubt_below.borrow_mut();
    asked.entry(d).or_insert(who);
}

/// The classes whose instances may gain a field (`Views::added_classes`) are asked for, all of them.
pub(crate) fn told_all_fields(cx: &Ctx) {
    cx.views_early.doubt_all.set(true);
}

/// Did the round ask about one of `classes` ([`told_no_field`], [`told_no_field_below`])? Who did, for
/// `VELT_SEMA_TIMINGS`.
fn asked_of(cx: &Ctx, classes: &[String]) -> bool {
    if classes.is_empty() {
        return false;
    }
    let asked = cx.views_early.doubt_classes.borrow();
    let name = |d: &DefId| cx.adt(*d).map(|a| a.qual_name.clone());
    let mut of: Vec<_> = (asked.iter())
        .filter_map(|(d, who)| Some((name(d).filter(|n| classes.contains(n))?, who)))
        .map(|(n, who)| format!("{n} by {}:{}", who.file(), who.line()))
        .collect();
    let below = cx.views_early.doubt_below.borrow();
    if !below.is_empty() {
        let gains = |d: DefId| Some(&cx.adt(d)?.qual_name).filter(|n| classes.contains(n));
        for &d in cx.adt_defs().iter() {
            let Some(n) = gains(d) else { continue };
            let base = |d: &DefId| Some(cx.class_of(cx.adt(*d)?.base?)?.0);
            let chain = std::iter::successors(Some(d), base).take(64);
            let who = chain.filter_map(|d| below.get(&d)).next();
            of.extend(who.map(|who| format!("{n} by {}:{}", who.file(), who.line())));
        }
    }
    of.sort_unstable();
    if !of.is_empty() {
        crate::timings::say(|| format!("views: fields of classes asked: {}", told(&of)));
    }
    cx.views_early.doubt_all.get() || !of.is_empty()
}

/// At the end of a round that expected views that add fields: takes those of `classes`, which it found
/// to gain one, that nobody asked about. The next round would be this one again for them. What is left
/// of `classes` needs that round.
pub(super) fn take_unasked(
    cx: &mut Ctx,
    assumed: &mut Assumed,
    classes: Vec<String>,
) -> Vec<String> {
    if classes.is_empty() || asked_of(cx, &classes) || off() {
        return classes;
    }
    crate::timings::mark("mark: views: a class's fields without a round");
    grow(&mut cx.object_impls.views.added_classes, classes.clone());
    grow(&mut assumed.added_classes, classes);
    vec![]
}

/// Once the bodies are checked (module docs).
///
/// To see a wrong answer taken back, let it go on where [`ask`] finds [`Found::None`], as if there
/// were views: of the goldens with a `new Proxy`, those with casts through `any` that make no view
/// (`lang/private_field_behind_proxy`, `lang/proxy_binds_collection_methods`) then take a round
/// "no views" more, and must come out as they do without.
pub(crate) fn decide(cx: &mut Ctx) {
    let views = &cx.object_impls.views;
    let std = cx.makes_unit();
    if std || views.refused || !views.asked() || cx.any.is_none() || off() {
        return;
    }
    // Without a `Proxy` of the program's own, nearly every use of an `any` asks. The slots are those
    // a check that expects views gives the program (`demand_proxy`).
    if !cx.any.as_ref().is_some_and(|a| a.members) || !cx.program_constructs_proxies() {
        return;
    }
    let new = !cx.object_impls.views.expected;
    if let Some(who) = cx.views_early.doubt.get().filter(|_| new) {
        return crate::timings::mark(who);
    }
    let found = match cx.views_early.found.take() {
        Some(found) => found,
        None => ask(cx),
    };
    cx.views_early.found = Some(found.clone());
    let Found::Views {
        extends,
        classes,
        tests,
    } = found
    else {
        return;
    };
    let more = extends && !cx.object_impls.views.extends;
    if let Some(who) = cx.views_early.doubt_extends.get().filter(|_| more) {
        return crate::timings::mark(who);
    }
    let classes = more_than(&cx.object_impls.views.added_classes, classes);
    if asked_of(cx, &classes) {
        return crate::timings::mark("mark: views asked: a class's fields");
    }
    let tests = more_than(&cx.object_impls.views.tests, tests);
    if !new && !more && classes.is_empty() && tests.is_empty() {
        return;
    }
    crate::timings::mark("mark: views without a round");
    cx.take_tests(tests);
    cx.views_early.taken = true;
    cx.object_impls.views.expected = true;
    cx.object_impls.views.extends |= extends;
    grow(&mut cx.object_impls.views.added_classes, classes);
    crate::object_view_demand::demand_proxy(cx);
    // The hooks of keys that views add are live from here on, with what they reach.
    crate::body::lazy_std::reach(cx);
}

/// The question itself.
fn ask(cx: &mut Ctx) -> Found {
    crate::object_copies::note_view_uses(cx);
    cx.views_early.ask_now(true);
    let (accepted, all, extended) = cx.accepted_views();
    cx.views_early.ask_now(false);
    match accepted.is_empty() || !all {
        true => Found::None,
        false => Found::Views {
            extends: !extended.is_empty(),
            classes: match set_to("2") {
                true => vec![],
                false => crate::extra_keys::added_classes(cx, &extended),
            },
            tests: match set_to("2") {
                true => vec![],
                false => cx.tested_writes(),
            },
        },
    }
}

fn off() -> bool {
    set_to("1")
}

/// Is `VELT_VIEWS_ROUND` this?
fn set_to(value: &str) -> bool {
    std::env::var_os("VELT_VIEWS_ROUND").is_some_and(|v| v == value)
}

impl Ctx<'_> {
    /// The views this round went on with, once its error sets stand still: for a round something else
    /// starts, and for a reload of the check (module docs).
    pub(crate) fn note_early_views(&self, assumed: &mut Assumed) {
        if self.views_early.taken && self.copies_checked {
            assumed.views = true;
            assumed.view_extends |= self.object_impls.views.extends;
            let classes = self.object_impls.views.added_classes.clone();
            let classes = more_than(&assumed.added_classes, classes);
            grow(&mut assumed.added_classes, classes);
            let tests = self.object_impls.views.tests.clone();
            let tests = more_than(&assumed.view_tests, tests);
            grow(&mut assumed.view_tests, tests);
        }
    }

    /// The writes `tests` throw (`Views::tests`), which their bodies were checked without: a function that
    /// has one may throw, as lowering finds. Sorted.
    pub(super) fn take_tests(&mut self, tests: Vec<String>) {
        for (key, at) in &self.object_impls.views.untested {
            if tests.binary_search(key).is_ok() {
                self.throwing_ops.insert(*at);
                self.hidden_throws.insert(*at);
            }
        }
        grow(&mut self.object_impls.views.tests, tests);
    }

    /// Of the context a check keeps, copied before the end of its last round: the classes that end
    /// found ([`take_unasked`]), which the reload counts as known (`assumed`). No body it keeps asked
    /// about one; an edited one may, and nothing would look at its doubt. (No program is known where
    /// that gave a wrong answer: each one tried was refused, or asked while running.)
    pub(crate) fn note_late_classes(&mut self, assumed: &Assumed) {
        let known = &mut self.object_impls.views.added_classes;
        grow(known, more_than(known, assumed.added_classes.clone()));
    }

    /// Does the check of the edited bodies know every class its end counts as known?
    pub(crate) fn knows_classes(&self, assumed: &Assumed) -> bool {
        let known = &self.object_impls.views.added_classes;
        assumed.added_classes.iter().all(|c| known.contains(c))
    }
}
