//! The checks after the mode inference in a kept check's reload (`crate::kept`), by the answers the
//! kept check gave.
//!
//! *Other* is a definition that is not as in the kept check where these checks begin, in its body or
//! its record: a function edited, or one a pass before left otherwise. *Reach* is the functions other,
//! and all that reach one, however far (`ownership::reach`). A function that isn't in reach has
//! everything below it as in the kept check: its body, those it names, those they name. So what a check
//! finds of it from these is what the kept check found, and it isn't asked again.
//!
//! What a check goes by beside that is said where it is made again or compared
//! (`ownership::exclusive::again`). Where any of it is another, the check goes over the whole program:
//! a class, a variable, a type or an implementation that is other; a function in reach that runs
//! without being named (a hook, a generator).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::facts::{Known, Record};
use crate::hir::{Def, DefId, TyId};
use crate::kept_rules::{differing, written, Written};
use crate::module_state::called_by_c;
use crate::ownership::exclusive::again as exclusive;
use crate::ownership::reach::{below, outer, Reach};
use crate::ownership::WeakCrossings;
use crate::units::codec::{content_of, shape_of};

/// What the kept check answered.
pub(crate) struct Kept {
    /// What the passes before had written of the definitions, over what a reload shares with it.
    before: (Written, Written),
    /// How many definitions there were. A pass may add one that a reload doesn't, for a part of std the
    /// program used and no longer does. (Where a reload has as many, a number may mean another one: each
    /// is compared by what it holds, [`differing`], and all that reach one that differs are asked again.)
    definitions: usize,
    surroundings: [u64; 3],
    /// How many types there were at first.
    types: usize,
    reach: Reach,
    /// The functions that run without being named: hooks, generators.
    unnamed: FxHashSet<DefId>,
    exclusive: exclusive::Kept,
    /// The module's variables, each as numbers for what it holds but for places ([`shape`]).
    variables: FxHashMap<DefId, (u64, u64)>,
}

/// Variable `d` but for places: the closures its value makes are functions of their own, whose
/// length moves what follows them in it.
fn shape(cx: &Ctx, d: DefId) -> (u64, u64) {
    let i = d.0 as usize;
    (shape_of(&cx.defs[i]), shape_of(&cx.info[i]))
}

/// What the checks read of the program beside its definitions: its types from `types` on, the
/// implementations, the functions used as values.
pub(crate) fn surroundings(cx: &Ctx, types: usize) -> [u64; 3] {
    let table = &cx.ty.table;
    let types: Vec<u64> = (types..table.len())
        .map(|t| content_of(table.kind(TyId(t as u32))))
        .collect();
    let values: Vec<DefId> = cx.fn_values.iter().map(|v| v.0).collect();
    [
        content_of(&types),
        content_of(&cx.impls),
        content_of(&values),
    ]
}

fn before(cx: &Ctx) -> (Written, Written) {
    (written(&cx.defs, |_| false), written(&cx.info, |_| false))
}

impl Kept {
    /// Runs `check_exclusive` over the whole program and keeps its answers. `None` where a reload can't
    /// go by them.
    pub(crate) fn of(cx: &mut Ctx, types: usize) -> Option<Kept> {
        let before = before(cx);
        let definitions = cx.defs.len();
        let surroundings = surroundings(cx, types);
        velt_common::give_up::point();
        let reach = Reach::of(cx);
        let unnamed = unnamed(cx);
        let variables = (0..cx.info.len() as u32)
            .map(DefId)
            .filter(|d| d.0 >= cx.unit_base && matches!(cx.info[d.0 as usize], DefInfo::Global(_)))
            .map(|d| (d, shape(cx, d)))
            .collect();
        velt_common::give_up::point();
        let exclusive = exclusive::Kept::of(cx)?;
        Some(Kept {
            before,
            definitions,
            surroundings,
            types,
            reach,
            unnamed,
            exclusive,
            variables,
        })
    }

    /// The functions of a reload's `cx`, before the checks, that are other than in the kept check.
    /// `Err`: more than functions is.
    pub(crate) fn other(&self, cx: &Ctx) -> Result<Vec<DefId>, String> {
        if cx.defs.len() < self.definitions {
            return Err("fewer definitions".into());
        }
        let now = before(cx);
        let (defs, records) = (now.0.len(), now.1.len());
        crate::check_work::add_written(defs, records);
        crate::timings::say(|| {
            format!("kept: {defs} definitions and {records} records written since the modes")
        });
        let mut other = differing(&cx.defs, (&self.before.0, &now.0));
        other.extend(differing(&cx.info, (&self.before.1, &now.1)));
        other.sort_unstable();
        other.dedup();
        // One is what it was where only functions its value makes are other: those are here themselves.
        other.retain(|d| {
            self.variables
                .get(d)
                .is_none_or(|was| shape(cx, *d) != *was)
        });
        let is_fn = |d: &DefId| {
            let i = d.0 as usize;
            matches!(
                (&cx.defs[i], &cx.info[i]),
                (Some(Def::Fn(_)), DefInfo::Fn(_))
            )
        };
        if let Some(d) = other.iter().find(|d| !is_fn(d)) {
            let name = crate::kept_rules::name(cx, d.0 as usize);
            return Err(format!("`{name}` is another"));
        }
        if surroundings(cx, self.types) != self.surroundings {
            return Err("other types, implementations or function values".into());
        }
        Ok(other)
    }

    /// `check_exclusive` of a reload in which `other` are the functions that are other. `Err`, and `cx`
    /// as it was: over the whole program, and why.
    pub(crate) fn check_exclusive(&self, cx: &mut Ctx, other: &[DefId]) -> Result<(), String> {
        let mut reach = self.reach.up(cx, other);
        if self.is_unnamed_in(cx, &reach) {
            return Err("the edit reaches a hook or a generator".into());
        }
        let fns = cx.unit_fns();
        reach.extend(self.exclusive.around.iter().map(|d| outer(cx, *d)));
        let reach: Vec<DefId> = (fns.into_iter())
            .filter(|d| reach.contains(&outer(cx, *d)))
            .collect();
        crate::timings::say(|| format!("kept: {} other, {} asked again", other.len(), reach.len()));
        (self.exclusive.again(cx, other, &reach)).map_err(String::from)
    }
}

impl Kept {
    /// [`Self::check_exclusive`] for the functions `all`, of which every other knows what it knew.
    pub(crate) fn exclusive_alone(&self, cx: &mut Ctx, all: &[DefId]) -> Result<(), &'static str> {
        if all.iter().any(|d| self.unnamed.contains(d)) {
            return Err("a hook or a generator");
        }
        self.exclusive.alone(cx, all)
    }

    /// The functions outside every other that reach one of `other` ([`Reach::up`]).
    pub(crate) fn reached(&self, cx: &Ctx, other: &[DefId]) -> FxHashSet<DefId> {
        self.reach.up(cx, other)
    }

    /// Do the functions `other` reach one that runs without being named?
    fn reaches_unnamed(&self, cx: &Ctx, other: &[DefId]) -> bool {
        self.is_unnamed_in(cx, &self.reach.up(cx, other))
    }

    fn is_unnamed_in(&self, cx: &Ctx, reach: &FxHashSet<DefId>) -> bool {
        (self.unnamed.iter()).any(|d| reach.contains(&outer(cx, *d)))
    }
}

/// The functions of the program that run without being named.
fn unnamed(cx: &Ctx) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    for info in cx.info.iter() {
        if let DefInfo::Adt(a) = info {
            let hooks = crate::ownership::exclusive::hooks_of(a);
            out.extend(hooks);
        }
    }
    let generators = cx
        .unit_fns()
        .into_iter()
        .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.is_generator));
    out.extend(generators);
    out
}

/// What the kept check found in the two checks of what runs under a lock (`ownership::check_locked`,
/// `module_state::check_locked_access`).
///
/// They look downwards: at the callbacks of `with`, `read` and `write` ([`Callbacks`]) and all that runs
/// below them. Where none of that is other, no function that tells which they are is, and the functions that
/// are say of locks what the program said (`crate::facts::Said::locks_after_modes`), all they look at is as
/// in the kept check, and so is what they find: a function that runs under a lock now and didn't before is
/// named by one below a lock, which would be other, or given to one that takes a function there, which the
/// record tells.
///
/// A body one of them changed is put back only over the body it was made of.
pub(crate) struct Locks {
    /// How many definitions there were ([`Kept`]).
    definitions: usize,
    callbacks: Callbacks,
    below: FxHashSet<DefId>,
    /// The program converts an `any` to a type parameter somewhere.
    generic: bool,
    /// The functions C calls, which are asked about as a lock's callbacks are.
    by_c: Vec<DefId>,
    record: Record,
    weak: WeakCrossings,
    /// The functions `check_locked` changed, with what they held before and as it left them.
    changed: Vec<(DefId, u64, Def)>,
    lock_free: FxHashSet<DefId>,
    viewless: FxHashSet<DefId>,
    refused: Vec<DefId>,
}

/// The callbacks of a program's locks, as `ownership::check_locked` resolves them.
#[derive(Default)]
pub(crate) struct Callbacks {
    /// They and all that is below them (`ownership::reach::below`).
    below: FxHashSet<DefId>,
    /// The functions outside every other that told which they are: that make them, give them on or
    /// return them.
    told_by: FxHashSet<DefId>,
    /// One of them isn't known: any function value may be it.
    unknown: bool,
}

impl Callbacks {
    pub(crate) fn of(
        cx: &mut Ctx,
        run: Vec<DefId>,
        looked: &FxHashSet<DefId>,
        unknown: bool,
    ) -> Callbacks {
        let told_by = run.iter().chain(looked).map(|d| outer(cx, *d)).collect();
        Callbacks {
            below: below(cx, run),
            told_by,
            unknown,
        }
    }
}

/// [`Locks`] between the two checks.
pub(crate) struct LockDraft {
    definitions: usize,
    record: Record,
    weak: WeakCrossings,
    changed: Vec<(DefId, u64, Def)>,
    clean: bool,
}

impl LockDraft {
    /// Runs `check_locked` over the whole program.
    /// `known`: the names the kept check has numbers for already.
    pub(crate) fn of(cx: &mut Ctx, known: Known) -> (WeakCrossings, LockDraft) {
        let fns = cx.unit_fns();
        let record =
            crate::timings::pass("kept: what functions say", || Record::of(cx, &fns, known));
        let hashed = |cx: &Ctx| -> Vec<u64> {
            let of = |d: &DefId| content_of(&cx.defs[d.0 as usize]);
            fns.iter().map(of).collect()
        };
        let (before, reported) = (hashed(cx), cx.diags.len());
        let weak = crate::ownership::check_locked(cx);
        let clean = cx.diags.len() == reported;
        let changed = (fns.iter().zip(before).zip(hashed(cx)))
            .filter(|((_, was), is)| was != is)
            .filter_map(|((d, was), _)| Some((*d, was, cx.defs[d.0 as usize].clone()?)))
            .collect();
        let draft = LockDraft {
            definitions: cx.defs.len(),
            record,
            weak: weak.clone(),
            changed,
            clean,
        };
        (weak, draft)
    }

    /// `check_locked_access` ran too. `callbacks`: those `check_locked` found; `below`: what that one
    /// found below its own; `generic`: the program converts an `any` to a type parameter; `refused`: so many variables were refused before.
    pub(crate) fn done(
        self,
        cx: &Ctx,
        (callbacks, below): (Callbacks, FxHashSet<DefId>),
        generic: bool,
        refused: usize,
    ) -> Option<Locks> {
        self.clean.then(|| Locks {
            definitions: self.definitions,
            callbacks,
            below,
            generic,
            by_c: called_by_c(cx),
            record: self.record,
            weak: self.weak,
            changed: self.changed,
            lock_free: cx.lock_free_callbacks.clone(),
            viewless: cx.viewless_callbacks.clone(),
            refused: cx.state_refused[refused..].to_vec(),
        })
    }
}

impl Locks {
    /// Does one of the functions `all` run under a lock, or say which function does?
    pub(crate) fn concern(&self, cx: &Ctx, all: &[DefId]) -> bool {
        let locks = &self.callbacks;
        all.iter().any(|d| {
            self.below.contains(d)
                || locks.below.contains(d)
                || locks.told_by.contains(&outer(cx, *d))
        })
    }

    /// Where the functions `other` are other: why they don't hold, if they don't.
    pub(crate) fn refused(
        &self,
        cx: &mut Ctx,
        kept: &Kept,
        other: &[DefId],
    ) -> Option<&'static str> {
        if cx.defs.len() < self.definitions {
            return Some("fewer definitions");
        }
        let locks = &self.callbacks;
        if locks.unknown && !other.is_empty() {
            return Some("a callback of a lock that isn't known");
        }
        if called_by_c(cx) != self.by_c {
            return Some("the functions C calls");
        }
        let below = |d: &DefId| self.below.contains(d) || locks.below.contains(d);
        if other.iter().any(below) {
            return Some("what runs under a lock");
        }
        if other.iter().any(|d| locks.told_by.contains(&outer(cx, *d))) {
            return Some("what gives a lock its callback");
        }
        if !locks.below.is_empty() && kept.reaches_unnamed(cx, other) {
            return Some("the edit reaches a hook or a generator");
        }
        let as_before =
            |(d, was, _): &(DefId, u64, Def)| content_of(&cx.defs[d.0 as usize]) == *was;
        if !self.changed.iter().all(as_before) {
            return Some("a body it changes");
        }
        crate::timings::pass("kept: what is said anew", || {
            self.record.news(cx, other, self.generic)
        })
    }

    pub(crate) fn check_locked(&self, cx: &mut Ctx) -> WeakCrossings {
        for (d, _, def) in &self.changed {
            cx.defs[d.0 as usize] = Some(def.clone());
        }
        self.weak.clone()
    }

    pub(crate) fn check_locked_access(&self, cx: &mut Ctx) {
        cx.lock_free_callbacks = self.lock_free.clone();
        cx.viewless_callbacks = self.viewless.clone();
        cx.state_refused.extend(&self.refused);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of `definitions` definitions, all functions left out.
    fn program(definitions: usize) -> Ctx<'static> {
        let mut cx = Ctx::new(&[], 0);
        (0..definitions).for_each(|_| cx.defs.push(None));
        cx
    }

    /// What a pass after the modes made in the kept check isn't there where an edit no longer needs it.
    #[test]
    fn fewer_definitions_ask_the_whole_program() {
        let mut kept = Kept::of(&mut program(0), 0).expect("the answers");
        // One more was written, as the pass that makes it does.
        (kept.definitions, _) = (3, kept.before.0.insert(2, 7));
        let why = kept.other(&program(2));
        assert_eq!(why.unwrap_err(), "fewer definitions");
    }
}
