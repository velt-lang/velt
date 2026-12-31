//! Which closures change what they captured ([`super::record`]), in a kept check's reload
//! (`crate::kept_rules`): asked again of those alone that the edit reaches.
//!
//! What the walk of a closure goes by is its own body and all below it, which `ownership::reach` tells;
//! what it knows of the whole program ([`World`]), which is compared; and, where it looks sideways, the
//! program's function values and what its literals store in fields. A closure that looked sideways is
//! asked each time.
//!
//! A debug compiler asks all of them beside it and compares.

use std::cell::Cell;

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId, TyKind};
use crate::kept_rules::{checks, differs, Asked};
use crate::ownership::reach::outer;
use crate::timings::pass;

use super::changes::{in_library, Memo};
use super::fed::Field;
use super::holds::captured;
use super::record::{asking, clone_changes, closure_changes, holders, Holders};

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
    world: World,
    /// Those that change what they hold.
    held: FxHashSet<DefId>,
    /// Those whose walk looked sideways ([`super::settled::Settled::sideways`]).
    around: FxHashSet<DefId>,
}

/// What a walk goes by beside the bodies it goes through. Types are told by their numbers: a reload with
/// other types is refused before (`crate::kept_checks`).
#[derive(PartialEq, Eq)]
struct World {
    /// The fields that may be given a value that is not new, and those of them fed by key.
    fed: Option<FxHashSet<Field>>,
    by_key: FxHashSet<Field>,
    /// The types function values are made as, each with those of what one captured.
    made: FxHashSet<(TyId, Vec<TyId>)>,
    /// The types converted to dynamic values, and those they are converted to.
    converted: Vec<TyId>,
    extracted: Vec<TyId>,
    /// What the program's errors hold.
    thrown: Option<Vec<TyId>>,
    /// Which of the implementations are of types the program has.
    impls: Vec<bool>,
}

impl World {
    fn of(cx: &Ctx, memo: &Memo) -> World {
        let made = |&(g, ty): &(DefId, TyId)| {
            let ty = match cx.ty.kind(ty) {
                TyKind::FnPtr { .. } => Some(ty),
                // One of a type of its own fits every call.
                _ => None,
            };
            let of = match &cx.defs[g.0 as usize] {
                Some(Def::Fn(f)) => captured(f).collect(),
                _ => vec![],
            };
            (ty, of)
        };
        let mut set = FxHashSet::default();
        for (ty, mut of) in memo.lits.made().iter().map(made) {
            of.sort_unstable_by_key(|t| t.0);
            of.dedup();
            set.insert((ty.unwrap_or(cx.ty.unit), of));
        }
        let dynamic = cx.local_async.dynamic(cx);
        World {
            fed: memo.fed.as_ref().clone(),
            by_key: memo.fed_sites.keys().copied().collect(),
            made: set,
            converted: dynamic.converted.clone(),
            extracted: dynamic.extracted.clone(),
            thrown: super::rejected::thrown_parts(cx).map(|ts| ts.to_vec()),
            impls: cx.impls.iter().map(|i| cx.has_impl(i)).collect(),
        }
    }

    /// What of it is another in `now`.
    fn differs(&self, now: &World) -> Option<&'static str> {
        let World {
            fed,
            by_key,
            made,
            converted,
            extracted,
            thrown,
            impls,
        } = self;
        let parts = [
            // (`fed` has them too.)
            (*by_key == now.by_key, "the fields fed by key"),
            (*fed == now.fed, "the fields given what isn't new"),
            (
                *made == now.made,
                "the functions made and what they capture",
            ),
            (*converted == now.converted, "the types converted to `any`"),
            (
                *extracted == now.extracted,
                "the types an `any` is converted to",
            ),
            (*thrown == now.thrown, "what errors hold"),
            (*impls == now.impls, "the types the program has"),
        ];
        parts.iter().find(|p| !p.0).map(|p| p.1)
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
    let Holders { closures, clones } = holders(cx)?;
    // Only closures and library clone methods ask what their bodies change.
    if closures.is_empty() && clones.iter().all(|&(m, _)| !in_library(cx, m)) {
        cx.changes_held.extend(clones.into_iter().map(|(m, _)| m));
        return None;
    }
    let mut memo = asking(cx, &closures);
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
    (keep && !was_cut(&memo)).then(|| Kept {
        world: World::of(cx, &memo),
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
        let Holders { closures, clones } = holders(cx).ok_or("nothing asks for them now")?;
        let mut memo = asking(cx, &closures);
        let now = pass("captures: the rest of the program", || World::of(cx, &memo));
        if let Some(why) = self.world.differs(&now) {
            return Err(why);
        }
        let mut held = vec![];
        let stands = |cx: &Ctx, d| !reach.contains(&outer(cx, d)) && !self.around.contains(&d);
        let mut asked = 0;
        for c in closures {
            let changes = match stands(cx, c) {
                true => self.held.contains(&c),
                false => {
                    asked += 1;
                    closure_changes(cx, c, &mut memo)
                }
            };
            held.extend(changes.then_some(c));
        }
        for (m, this) in clones {
            let changes = match stands(cx, m) {
                true => self.held.contains(&m),
                false => clone_changes(cx, (m, this), &mut memo),
            };
            held.extend(changes.then_some(m));
        }
        if was_cut(&memo) {
            return Err("a walk the stack ended");
        }
        crate::timings::say(|| format!("kept: {asked} closures asked again"));
        cx.changes_held.extend(held);
        Ok(())
    }
}
