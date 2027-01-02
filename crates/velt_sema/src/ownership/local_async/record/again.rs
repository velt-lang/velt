//! Which closures change what they captured ([`super`]), in a kept check's reload
//! (`crate::kept_rules`): asked again of those alone that the edit reaches.
//!
//! What the walk of a closure goes by is its own body and all below it, which `ownership::reach` tells;
//! what it knows of the whole program, which stands where the edit says nothing new and leaves nothing out
//! ([`super::says`]); and, where it looks sideways, the
//! program's function values and what its literals store in fields. A closure that looked sideways is
//! asked each time.
//!
//! A debug compiler asks all of them beside it and compares.

use std::cell::Cell;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};
use crate::kept_rules::{checks, differs, Asked};
use crate::timings::pass;

use super::super::changes::{in_library, Memo};
use super::super::fed::Field;
use super::super::keyed::Site;
use super::super::named::Dynamic;
use super::super::targets::Literals;
use super::says::Said;
use super::{asked_for, asking, clone_changes, closure_changes, holders, walks, Holders};

thread_local! {
    /// Why this thread's last check asked all of them; `None`: it didn't.
    static LEFT: Cell<Option<&'static str>> = const { Cell::new(Some(NONE_KEPT)) };
}

const NONE_KEPT: &str = "no answers are kept";

/// Why this thread's last check asked all of them, once: `None`, only those the edit reaches.
pub(crate) fn left() -> Option<&'static str> {
    LEFT.replace(Some(NONE_KEPT))
}

/// What a kept check found.
pub(crate) struct Kept {
    /// What the program says to the walks, by which the rest holds.
    said: Said,
    /// What the walks know of the program.
    lits: Rc<Literals>,
    fed: Rc<Option<FxHashSet<Field>>>,
    fed_sites: Rc<FxHashMap<Field, Site>>,
    converted: Vec<TyId>,
    extracted: Vec<TyId>,
    /// What the program's errors hold.
    thrown: Option<Rc<[TyId]>>,
    around_all: World,
    /// Those that change what they hold.
    held: FxHashSet<DefId>,
    /// Those whose walk looked sideways ([`super::super::settled::Settled::sideways`]).
    around: FxHashSet<DefId>,
}

/// What a walk goes by beside the code of the definitions. Types are told by their numbers: a reload with
/// other types is refused before (`crate::kept_checks`).
#[derive(PartialEq, Eq)]
struct World {
    /// Are the closures read, or the `clone()`s alone?
    read: bool,
    gives_cause: bool,
    /// Which of the implementations are of types the program has.
    impls: Vec<bool>,
}

impl World {
    fn of(cx: &Ctx, read: bool) -> World {
        World {
            read,
            gives_cause: crate::names_cause::gives_cause(cx),
            impls: cx.impls.iter().map(|i| cx.has_impl(i)).collect(),
        }
    }

    /// What of it is another in `now`.
    fn differs(&self, now: &World) -> Option<&'static str> {
        let World {
            read,
            gives_cause,
            impls,
        } = self;
        if *read != now.read {
            return Some("what lowering asks for");
        }
        if *gives_cause != now.gives_cause {
            return Some("whether errors have causes");
        }
        (*impls != now.impls).then_some("the types the program has")
    }
}

/// Puts the holders that change what they hold in `Ctx::changes_held`.
pub(super) fn run(cx: &mut Ctx) {
    let (rules, other) = match &cx.rules {
        Asked::On(rules, _) => (rules.clone(), None),
        Asked::ByToo(rules, Some(other), _) => (rules.clone(), Some(other.clone())),
        _ => {
            whole(cx, false);
            return;
        }
    };
    let Some(other) = other else {
        if let Some(kept) = whole(cx, true) {
            rules.keep_captures(kept);
        }
        return;
    };
    let twin = checks().then(|| cx.clone());
    let kept = rules.captures().ok_or(NONE_KEPT);
    let done = kept.and_then(|kept| {
        let reach = rules.reached(cx, &other).ok_or(NONE_KEPT)?;
        kept.again(cx, &reach)
    });
    LEFT.set(done.err());
    if let Err(why) = done {
        crate::timings::say(|| format!("kept: captures over the whole program: {why}"));
        cx.local_async = Default::default();
        whole(cx, false);
        return;
    }
    if let Some(mut twin) = twin {
        whole(&mut twin, false);
        if let Some(what) = differs(cx, &twin) {
            panic!("ICE: the closures that reach an edited function alone gave another program: {what}");
        }
    }
}

/// Asks all of them. `keep`: with what a reload goes by, where it can.
fn whole(cx: &mut Ctx, keep: bool) -> Option<Kept> {
    let read = asked_for(cx)?;
    let all = (cx.unit_base..cx.defs.len() as u32).map(DefId);
    let Holders { closures, clones } = holders(cx, all, read);
    // Only closures and library clone methods ask what their bodies change.
    if closures.is_empty() && clones.iter().all(|&(m, _)| !in_library(cx, m)) {
        cx.changes_held.extend(clones.into_iter().map(|(m, _)| m));
        return None;
    }
    let (mut memo, keyed) = asking(cx, &closures);
    let mut asked = Answers::default();
    for c in closures {
        let changes = closure_changes(cx, c, &mut memo);
        asked.add(c, changes, &mut memo);
    }
    for (m, this) in clones {
        let changes = clone_changes(cx, (m, this), &mut memo);
        asked.add(m, changes, &mut memo);
    }
    cx.changes_held.extend(&asked.held);
    if !keep || was_cut(&memo) {
        return None;
    }
    let said = pass("kept: what is said of captures", || {
        Said::of(cx, &memo.lits, keyed)
    });
    crate::timings::say(|| {
        let (definitions, all, facts) = said.size();
        format!(
            "kept: {definitions} definitions say {all} things of captures, {facts} different ones"
        )
    });
    let dynamic = cx.local_async.dynamic(cx);
    Some(Kept {
        said,
        lits: memo.lits.clone(),
        fed: memo.fed.clone(),
        fed_sites: memo.fed_sites.clone(),
        converted: dynamic.converted.clone(),
        extracted: dynamic.extracted.clone(),
        thrown: super::super::rejected::thrown_parts(cx),
        around_all: World::of(cx, read),
        held: asked.held,
        around: asked.around,
    })
}

#[derive(Default)]
struct Answers {
    held: FxHashSet<DefId>,
    around: FxHashSet<DefId>,
}

impl Answers {
    fn add(&mut self, d: DefId, changes: bool, memo: &mut Memo) {
        if changes {
            self.held.insert(d);
        }
        if (memo.settled.as_mut()).is_some_and(|s| s.looked_sideways()) {
            self.around.insert(d);
        }
    }
}

fn was_cut(memo: &Memo) -> bool {
    memo.settled.as_ref().is_some_and(|s| s.was_cut())
}

impl Kept {
    /// Asks those in `reach`, the functions outside every other that reach one that is other, and those
    /// that looked sideways. `Err`, and nothing put down: over the whole program, and why.
    fn again(&self, cx: &mut Ctx, reach: &FxHashSet<DefId>) -> Result<(), &'static str> {
        let read = asked_for(cx).ok_or("nothing asks for them now")?;
        if let Some(why) = self.around_all.differs(&World::of(cx, read)) {
            return Err(why);
        }
        self.lits.forget_found();
        // First of what takes time: an edit that says something new is over the whole program then.
        let (now, were) = pass("kept: what is said of captures anew", || {
            self.said.news(cx, &self.lits, reach)
        })?;
        // As a pass that gathers them leaves them for the walks.
        cx.local_async.found_before(
            self.lits.clone(),
            Dynamic::new(self.converted.clone(), self.extracted.clone()),
        );
        let (fed, fed_sites) = (self.fed.clone(), self.fed_sites.clone());
        let mut memo = walks(self.lits.clone(), fed, fed_sites);
        _ = memo.types.thrown.set(self.thrown.clone());
        let start = std::time::Instant::now();
        let asked = self.around.iter().filter(|d| !were.contains(d)).copied();
        let mut asked: Vec<DefId> = asked.chain(now).collect();
        asked.sort_unstable();
        asked.dedup();
        let stands = (self.held.iter()).filter(|d| !were.contains(d) && !self.around.contains(d));
        let mut held: Vec<DefId> = stands.copied().collect();
        let Holders { closures, clones } = holders(cx, asked.into_iter(), read);
        let asked = closures.len() + clones.len();
        for c in closures {
            held.extend(closure_changes(cx, c, &mut memo).then_some(c));
        }
        for m in clones {
            held.extend(clone_changes(cx, m, &mut memo).then_some(m.0));
        }
        if was_cut(&memo) {
            return Err("a walk the stack ended");
        }
        crate::timings::say(|| {
            let took = start.elapsed();
            format!("kept: {asked} asked again in {took:?}")
        });
        cx.changes_held.extend(held);
        Ok(())
    }
}
