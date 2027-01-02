//! What a reload (`crate::kept`) asks again of the program's own source: the answers read off the
//! syntax trees alone that a check's bodies went by, whatever body they are of. A body the edit leaves
//! alone isn't checked again: with the last `new Proxy` gone it would still read every object as one that
//! may be a proxy.
//!
//! Each module's part is kept with the check (`ForReload::answers`), so a save looks through the edited
//! files alone: the reload has compared the others' trees by then.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::body::expr::own_facts::Finds;
use crate::body::expr::proxy::makes_proxies;
use crate::body::expr::proxy_field_errors::ModuleTraps;
use crate::called_params::ModuleParams;
use crate::ctx::Ctx;
use crate::SourceModule;

/// What one module's source tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OfModule {
    makes_proxies: bool,
    /// [`Finds::of_module`].
    facts: (u16, u16),
    traps: ModuleTraps,
    params: ModuleParams,
    /// [`crate::names_cause::of_module`].
    cause: (bool, bool),
}

impl OfModule {
    /// That of `m`, one of the program's own modules.
    fn of(m: &SourceModule) -> Option<OfModule> {
        (!m.is_std).then(|| OfModule {
            makes_proxies: makes_proxies(&m.ast),
            facts: Finds::of_module(&m.ast),
            traps: ModuleTraps::of(&m.ast),
            params: ModuleParams::of(&m.ast),
            cause: crate::names_cause::of_module(&m.ast),
        })
    }

    pub(crate) fn each(modules: &[SourceModule]) -> Vec<Option<OfModule>> {
        let weight = crate::par::module_weight(modules.iter().filter(|m| !m.is_std));
        crate::par::map(modules, weight, OfModule::of)
    }
}

/// The program's answers.
struct Answers {
    /// `FnCx::constructs_proxies`.
    makes_proxies: bool,
    /// `FnCx::program_facts`.
    facts: u16,
    /// `Ctx::only_called`.
    only_called: FxHashSet<Span>,
    /// Whether it names a `cause`, and other than to read it (`crate::names_cause`): what of std is
    /// live, and what an error may hold.
    cause: (bool, bool),
}

impl Answers {
    fn of<'a>(modules: impl Iterator<Item = &'a OfModule>) -> Answers {
        let modules: Vec<&OfModule> = modules.collect();
        let all = || modules.iter().copied();
        let facts = all().fold((0, 0), |f, m| (f.0 | m.facts.0, f.1 | m.facts.1));
        let read = if Finds::read_too(facts.0) { facts.1 } else { 0 };
        Answers {
            makes_proxies: all().any(|m| m.makes_proxies),
            facts: facts.0 | read | ModuleTraps::of_all(all().map(|m| &m.traps)),
            only_called: ModuleParams::of_all(all().map(|m| &m.params)),
            cause: all().fold((false, false), |c, m| (c.0 | m.cause.0, c.1 | m.cause.1)),
        }
    }
}

/// `Err` where an edit gives the program's source another answer than the bodies of a kept check went
/// by. `cx` is a clone of that check with the `edited` modules in place, each with its index. A question
/// nobody asked is left open, for whoever asks it now.
pub(crate) fn ask_again(cx: &mut Ctx, edited: &[(usize, SourceModule)]) -> Result<(), String> {
    crate::timings::pass("kept: source answers", || same_answers(cx, edited))?;
    if matches!(cx.tag_written.take(), (1.., false)) && cx.writes_string_tag() {
        return Err("the edit writes the program's first `[Symbol.toStringTag]`".into());
    }
    if !crate::timings::pass("kept: element movers", || cx.same_movers()) {
        return Err("the edit changes whether a function may move the elements of an array".into());
    }
    Ok(())
}

fn same_answers(cx: &mut Ctx, edited: &[(usize, SourceModule)]) -> Result<(), String> {
    // One walk's answers, of the modules there were.
    cx.source_facts = None;
    let was = cx.for_reload.answers.clone();
    let new: Vec<(usize, OfModule)> = (edited.iter())
        .filter_map(|(i, m)| Some((*i, OfModule::of(m)?)))
        .filter(|(i, m)| was.get(*i).and_then(Option::as_ref) != Some(m))
        .collect();
    if new.is_empty() {
        return Ok(());
    }
    let is = |i: usize| new.iter().find(|n| n.0 == i).map(|n| &n.1);
    let now = (was.iter().enumerate()).filter_map(|(i, m)| is(i).or(m.as_ref()));
    let own = was.iter().flatten().count();
    let (was, now) = (Answers::of(was.iter().flatten()), Answers::of(now));
    // By module as by one walk, where no generated module came after them.
    debug_assert!(
        cx.modules.iter().filter(|m| !m.is_std).count() != own
            || cx.object_copies.makes_proxies != Some(true)
            || cx.object_copies.trap_proxies.is_none_or(|f| f == was.facts),
        "ICE: {:b} of the program's modules, {:?} of its source",
        was.facts,
        cx.object_copies.trap_proxies
    );
    let same = |p: &Span| was.only_called.contains(p) == now.only_called.contains(p);
    let other = cx.object_copies.makes_proxies.is_some() && was.makes_proxies != now.makes_proxies
        || cx.object_copies.trap_proxies.is_some() && was.facts != now.facts
        || was.cause != now.cause
        || !cx.for_fns.asked.iter().all(same);
    if other {
        return Err("the edit changes a fact of the program's source".into());
    }
    // Found again from the edited source if an edited body asks: of one that nobody asked about.
    cx.for_fns.called = None;
    Ok(())
}
