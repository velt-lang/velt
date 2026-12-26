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
//! program's bodies, in a context of its own. A check that keeps itself for `velt dev`, whose
//! reloads check the edited ones alone, doesn't ask early (`analysis::analyze` goes past
//! [`decide`]), and a reload that finds other views is refused (`rounds::unfinished`). std's bodies
//! from its unit (`crate::units`), and those a table knows (`crate::std_known`), are not checked
//! again in a round that expects views either: it has them as this one does.
//!
//! `VELT_VIEWS_ROUND=1` turns this off (for the tests, which compare the two).

use std::cell::{Cell, RefCell};

use rustc_hash::FxHashSet;

use super::assumed::{grow, more_than};
use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// The answer: are there views, does one of them add a field to its object (`Views::extends`), and to
/// which classes' instances (`Views::added_classes`)?
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Found {
    None,
    Views { extends: bool, classes: Vec<String> },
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
    /// Who asked whether views are expected, and was told no.
    doubt: Cell<Option<&'static str>>,
    /// Who asked whether an object may gain keys through one, and was told no.
    doubt_extends: Cell<Option<&'static str>>,
    /// The classes someone asked about whether an instance may gain a field, and was told no.
    doubt_classes: RefCell<FxHashSet<DefId>>,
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

/// Someone asked whether an instance of class `d` may gain a field (`Ctx::may_gain_field`), and is told
/// no: as [`expected`].
pub(crate) fn told_no_field(cx: &Ctx, d: DefId) {
    cx.views_early.doubt_classes.borrow_mut().insert(d);
}

/// Did the check of a body ask about one of `classes` ([`told_no_field`])?
fn asked_of(cx: &Ctx, classes: &[String]) -> bool {
    let asked = cx.views_early.doubt_classes.borrow();
    (asked.iter()).any(|&d| cx.adt(d).is_some_and(|a| classes.contains(&a.qual_name)))
}

/// Once the bodies are checked (module docs).
///
/// To see a wrong answer taken back, let it go on where [`ask`] finds [`Found::None`], as if there
/// were views: of the goldens with a `new Proxy`, those with casts through `any` that make no view
/// (`lang/private_field_behind_proxy`, `lang/proxy_binds_collection_methods`) then take a round
/// "no views" more, and must come out as they do without.
pub(crate) fn decide(cx: &mut Ctx) {
    let views = &cx.object_impls.views;
    let std = cx.units_stage == crate::units::Stage::Std;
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
    let Found::Views { extends, classes } = found else {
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
    if !new && !more && classes.is_empty() {
        return;
    }
    crate::timings::mark("mark: views without a round");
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
    cx.views_early.asking = true;
    let (accepted, all, extended) = cx.accepted_views();
    cx.views_early.asking = false;
    match accepted.is_empty() || !all {
        true => Found::None,
        false => Found::Views {
            extends: !extended.is_empty(),
            classes: crate::extra_keys::added_classes(cx, &extended),
        },
    }
}

fn off() -> bool {
    std::env::var_os("VELT_VIEWS_ROUND").is_some_and(|v| v == "1")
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
        }
    }
}
