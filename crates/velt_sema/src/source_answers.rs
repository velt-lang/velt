//! What a reload (`crate::kept`) asks again of the program's own source: the answers read off the
//! syntax trees alone that a check's bodies went by, whatever body they are of. A body the edit leaves
//! alone isn't checked again: with the last `new Proxy` gone it would still read every object as one that
//! may be a proxy.
//!
//! Each module's part is kept with the other scans of it (`crate::kept_scans`), so a save looks
//! through the edited files alone.

use std::sync::Arc;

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
}

impl OfModule {
    /// Those of the program's own modules.
    pub(crate) fn each(modules: &[SourceModule]) -> Vec<Arc<Option<OfModule>>> {
        crate::kept_scans::each("source answers", modules, |_, m| {
            (!m.is_std).then(|| OfModule {
                makes_proxies: makes_proxies(&m.ast),
                facts: Finds::of_module(&m.ast),
                traps: ModuleTraps::of(&m.ast),
                params: ModuleParams::of(&m.ast),
            })
        })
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
}

impl Answers {
    fn of(modules: &[Arc<Option<OfModule>>]) -> Answers {
        let all = || modules.iter().filter_map(|m| m.as_ref().as_ref());
        let facts = all().fold((0, 0), |f, m| (f.0 | m.facts.0, f.1 | m.facts.1));
        let read = if Finds::read_too(facts.0) { facts.1 } else { 0 };
        Answers {
            makes_proxies: all().any(|m| m.makes_proxies),
            facts: facts.0 | read | ModuleTraps::of_all(all().map(|m| &m.traps)),
            only_called: ModuleParams::of_all(all().map(|m| &m.params)),
        }
    }
}

/// `Err` where an edit gives the program's source another answer (`now`, by module) than the bodies of
/// a kept check went by (`was`). `cx` is a clone of that check with the edited modules in place. A
/// question nobody asked is left open, for whoever asks it now.
pub(crate) fn ask_again(
    cx: &mut Ctx,
    was: &[Arc<Option<OfModule>>],
    now: &[Arc<Option<OfModule>>],
) -> Result<(), String> {
    // One walk's answers, of the modules there were.
    cx.source_facts = None;
    if was == now {
        return Ok(());
    }
    let (was, now, own) = (Answers::of(was), Answers::of(now), was);
    // By module as by one walk, where no generated module came after them.
    let own = own.iter().filter(|m| m.is_some()).count();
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
        || !cx.for_fns.asked.iter().all(same);
    if other {
        return Err("the edit changes a fact of the program's source".into());
    }
    // Found again from the edited source if an edited body asks: of one that nobody asked about.
    cx.for_fns.called = None;
    Ok(())
}
