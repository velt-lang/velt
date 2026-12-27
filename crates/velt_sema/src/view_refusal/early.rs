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
//! it ([`Early::doubt`]), and the round is made again as before. In a program that constructs no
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

use std::cell::Cell;

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;

/// Who asks where a getter of an interface's implementation is made (`object_assigns.rs`).
const GETTER: &str = "mark: views asked: getter";

/// The answer: are there views, and does one of them add a field to its object (`Views::extends`)?
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    None,
    Views { extends: bool },
}

/// What this round found out about views before its end.
#[derive(Clone, Default)]
pub(crate) struct Early {
    /// It went on with views.
    taken: bool,
    /// What the question found, in this round or one before it (module docs).
    found: Option<Found>,
    /// The object types that get a field through a view, as found.
    extended: Vec<crate::hir::TyId>,
    /// The question is asked now, before throws are inferred.
    asking: bool,
    /// Who asked whether views are expected, and was told no.
    doubt: Cell<Option<&'static str>>,
    /// The bodies that asked, each with how often (`VELT_SEMA_TIMINGS`).
    pub(crate) asked: std::cell::RefCell<rustc_hash::FxHashMap<crate::hir::DefId, Vec<&'static str>>>,
    /// Who asked whether an object may gain keys through one, and was told no.
    doubt_extends: Cell<Option<&'static str>>,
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
        self.found
    }

    /// The question is asked now, before throws are inferred, or no longer.
    pub(super) fn ask_now(&mut self, now: bool) {
        self.asking = now;
    }

    pub(crate) fn asking(&self) -> bool {
        self.asking
    }
}

pub(crate) fn note(cx: &Ctx, who: &'static str) {
    if cx.object_impls.views.expected {
        return;
    }
    let d = cx.checking.last().copied().unwrap_or(crate::hir::DefId(u32::MAX));
    let mut asked = cx.views_early.asked.borrow_mut();
    let v = asked.entry(d).or_default();
    if !v.contains(&who) {
        v.push(who);
    }
}

pub(crate) fn report(cx: &Ctx) {
    if std::env::var_os("VELT_VIEWS_WHO").is_none() {
        return;
    }
    let asked = cx.views_early.asked.borrow();
    let std = |d: &crate::hir::DefId| cx.try_fn(*d).is_some_and(|f| cx.scopes[f.module].is_std);
    let own = asked.keys().filter(|d| !std(d)).count();
    let bodies = |s: bool| (0..cx.info.len() as u32).map(crate::hir::DefId)
        .filter(|d| cx.try_fn(*d).is_some_and(|f| f.state == crate::defs::BodyState::Done && f.kind != crate::defs::FnKind::Closure))
        .filter(|d| std(d) == s).count();
    let mut whos: std::collections::BTreeMap<(&str, bool), usize> = Default::default();
    for (d, v) in asked.iter() { for w in v { *whos.entry((w, std(d))).or_default() += 1; } }
    eprintln!("VIEWS-WHO own asked {own} of {} std asked {} of {} by {:?}", bodies(false), asked.len() - own, bodies(true), whos);
}

/// Does the check of a body expect views (`Views::expected`)? `who` asks, for `VELT_SEMA_TIMINGS`.
pub(crate) fn expected(cx: &Ctx, who: &'static str) -> bool {
    let yes = cx.object_impls.views.expected;
    note(cx, who);
    let doubt = &cx.views_early.doubt;
    // What an interface's getter was made as decides errors (`Ctx::check_adapter_writes`).
    if !yes && (doubt.get().is_none() || who == GETTER) {
        doubt.set(Some(who));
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

/// Once the bodies are checked (module docs).
///
/// To see a wrong answer taken back, let it go on where [`ask`] finds [`Found::None`], as if there
/// were views: of the goldens with a `new Proxy`, those with casts through `any` that make no view
/// (`lang/private_field_behind_proxy`, `lang/proxy_binds_collection_methods`) then take a round
/// "no views" more, and must come out as they do without.
pub(crate) fn decide(cx: &mut Ctx) {
    let views = &cx.object_impls.views;
    let std = cx.units_stage == crate::units::Stage::Std;
    if std::env::var_os("VELT_VIEWS_WHO").is_some() {
        eprintln!("VIEWS-DECIDE refused {} asked {} expected {} found {:?}", views.refused, views.asked(), views.expected, cx.views_early.found.map(|f| f != Found::None));
    }
    if std || views.refused || !views.asked() || cx.any.is_none() || off() {
        return;
    }
    // Without a `Proxy` of the program's own, nearly every use of an `any` asks. The slots are those
    // a check that expects views gives the program (`demand_proxy`).
    let checks = !crate::body::lazy_std::lowers(cx) && std::env::var_os("VELT_VIEWS_CHECK").is_none_or(|v| v != "0");
    if !checks
        && (!cx.any.as_ref().is_some_and(|a| a.members) || !cx.program_constructs_proxies())
    {
        return;
    }
    let new = !cx.object_impls.views.expected;
    if let Some(who) = cx.views_early.doubt.get().filter(|&who| new && (!checks || who == GETTER)) {
        return crate::timings::mark(who);
    }
    let found = match cx.views_early.found {
        Some(found) if !checks || found != Found::None => found,
        Some(_) => ask(cx),
        None => ask(cx),
    };
    cx.views_early.found = Some(found);
    if std::env::var_os("VELT_VIEWS_WHO").is_some() {
        eprintln!("VIEWS-FOUND {}", found != Found::None);
    }
    let Found::Views { extends } = found else {
        return;
    };
    let more = extends && !cx.object_impls.views.extends;
    if let Some(who) = cx.views_early.doubt_extends.get().filter(|_| more && !checks) {
        return crate::timings::mark(who);
    }
    if !new && !more {
        return;
    }
    crate::timings::mark("mark: views without a round");
    cx.views_early.taken = true;
    cx.object_impls.views.expected = true;
    cx.object_impls.views.extends |= extends;
    if checks {
        let extended = std::mem::take(&mut cx.views_early.extended);
        let classes = crate::extra_keys::added_classes(cx, &extended);
        for c in classes {
            if !cx.object_impls.views.added_classes.contains(&c) {
                cx.object_impls.views.added_classes.push(c);
            }
        }
        for t in cx.tested_writes() {
            if !cx.object_impls.views.tests.contains(&t) {
                cx.object_impls.views.tests.push(t);
            }
        }
    }
    if checks {
        // Nothing lowers the program: it needs no code of `Proxy`'s, and loading it here would have
        // the driver start over without its table of std's functions.
        return;
    }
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
    cx.views_early.extended.clone_from(&extended);
    match accepted.is_empty() || !all {
        true => Found::None,
        false => Found::Views {
            extends: !extended.is_empty(),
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
            let views = &self.object_impls.views;
            assumed.view_tests.extend(views.tests.iter().cloned());
            for c in &views.added_classes {
                if !assumed.added_classes.contains(c) {
                    assumed.added_classes.push(c.clone());
                }
            }
        }
    }
}
