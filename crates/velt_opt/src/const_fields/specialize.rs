//! Function specialization on constant closure arguments.
//!
//! When a call passes a pointer to an aggregate whose code field is a known function (a
//! closure `{ code, env }`) to a read-only param, the callee is cloned with that param's
//! known fields substituted, and the call is redirected to the clone. Inside the clone the
//! indirect calls through the param become direct (constfold) and then inlinable — what
//! Rust gets by monomorphizing over closure types. Calls in the clone that pass the param on
//! to other read-only params are specialized the same way, so recursive helpers
//! (`introsort` → `introsort`, `partition`, …) form a specialized family.
//!
//! Clones are memoized by (function, param, known fields) for the whole optimization run,
//! so later rounds reuse them instead of cloning clones.

use velt_vir::vir::{Callee, FuncId, Function, Linkage, Local, Operand, Program, Terminator};

use super::fields::{rewrite, Facts, Known};
use super::readonly::{is_bare, ReadOnly};
use super::slot_reads::env_pointers;
use super::slots::Slots;
use crate::inline::cost;

/// Callees bigger than this are not cloned (keeps code growth bounded).
const MAX_CLONE_COST: u64 = 6_000;
/// Clones made per optimization run at most.
const MAX_CLONES: usize = 64;
/// What the copies made for an environment's functions ([`Specializations::clone_env`]) may add
/// to a program in all, by [`cost`]: this share (one in so many) of the code that is not std's,
/// beyond the first [`ENV_CLONES_FIRST`]. Not of the whole program: std's part of a release build
/// comes from the build cache, so what a copy costs to build is measured against the rest. A
/// small wrapper has a copy for each of several functions it is made with, a large one for few:
/// 40 copies of a wrapper of 190 made a small program 12 % larger and 20 % slower to build, for
/// nothing, as such a wrapper's time is its own work and not its two calls; and 60 copies of a
/// small one, each inlined where it is called, gave the backend a fifth more to do.
const ENV_CLONES_SHARE: u64 = 50;
/// ...but the first so many copies of a program are made whatever they add, each of a function at
/// most [`ENV_CLONE_COST`] big: a wrapper with some work of its own is larger than a small
/// program's share, and its copy is what lets the captured setup's result be followed. The number
/// is what keeps a whole release build of 500 small made constants within 3 %; they count towards
/// the share, so such a program gets these and no more.
const ENV_CLONES_FIRST: usize = 16;
const ENV_CLONE_COST: u64 = 400;
/// How std's functions' names begin (velt_vir `mangle`: the module path `std/…`), and glue's.
const STD: &str = "_V3std";
const GLUE: &str = "_G";

/// Clones made so far in this optimization run.
#[derive(Default)]
#[cfg_attr(test, derive(Clone))]
pub(crate) struct Specializations {
    /// (original, param, fields) → clone.
    made: Vec<(FuncId, usize, Known, FuncId)>,
    /// Clone → the (param, fields) substitutions it already has.
    applied: Vec<(FuncId, usize, Known)>,
    /// How many were made, those forgotten too: each has a name of its own.
    count: usize,
    /// What is known of the module state (`slots`); `None` where the pass has nothing to do.
    pub(super) slots: Option<Slots>,
    /// What the copies made for environments cost so far, and may cost in all.
    env_cost: u64,
    env_room: u64,
    /// How many copies were made for environments.
    env_count: usize,
    /// The copies made for environments since [`Self::take_direct`], each with the functions its
    /// calls through the environment became calls of.
    direct: Vec<(FuncId, Vec<FuncId>)>,
}

impl Specializations {
    /// The clones there are, each with the function it was made of, in the order they were made.
    pub(crate) fn clones(&self) -> impl Iterator<Item = (FuncId, FuncId)> + '_ {
        self.made
            .iter()
            .map(|(original, .., clone)| (*original, *clone))
    }

    /// Looks through the program's module state, before the first round changes anything.
    pub(crate) fn note_slots(&mut self, program: &Program) {
        self.slots = Slots::find(program);
        if self.slots.is_none() {
            return;
        }
        let own = |f: &&Function| !f.symbol.starts_with(STD) && !f.symbol.starts_with(GLUE);
        let size: u64 = program.funcs.iter().filter(own).map(cost).sum();
        self.env_room = size / ENV_CLONES_SHARE;
    }

    /// The function to call instead of `func` with an environment (its first argument) that holds
    /// the functions `known` says: a copy of `func` where its reads of them are those functions.
    /// `None` when `func` can't have one (`env_pointers`) or the copies have cost enough.
    pub(super) fn clone_env(
        &mut self,
        program: &mut Program,
        func: FuncId,
        known: &Known,
        ro: &ReadOnly,
    ) -> Option<FuncId> {
        let same = |f: &FuncId, p: &usize, k: &Known| *f == func && *p == 0 && k == known;
        if let Some(&(.., clone)) = self.made.iter().find(|(f, p, k, _)| same(f, p, k)) {
            return Some(clone);
        }
        let original = program.funcs.get(func.0 as usize)?;
        if !original.has_body() {
            return None;
        }
        let original = original.whole();
        let size = cost(&original);
        let first = self.env_count < ENV_CLONES_FIRST && size <= ENV_CLONE_COST;
        if !first && self.env_cost + size > self.env_room {
            return None;
        }
        let pointers = env_pointers(&original, known, ro)?;
        let mut body = original.clone().into_owned();
        body.symbol = format!("{}$made{}", original.symbol, self.count);
        body.linkage = Linkage::Internal;
        let env = (Local(0), known.clone());
        let facts = Facts {
            pointers: pointers.into_iter().chain([env]).collect(),
            ..Facts::default()
        };
        rewrite(&mut body, &facts);
        let clone = FuncId(program.funcs.len() as u32);
        program.funcs.push(body);
        self.made.push((func, 0, known.clone(), clone));
        self.count += 1;
        self.env_cost += size;
        self.env_count += 1;
        self.direct.push((clone, known.codes()));
        Some(clone)
    }

    /// The copies made for environments since the last call, each with the functions it now calls
    /// directly: the next round inlines those calls whatever is left of the budget
    /// (`inline::Budget::made_direct`), one copy of a captured function for each copy made. What a
    /// captured function returns (the closure a setup makes) is known to its caller only then.
    pub(crate) fn take_direct(&mut self) -> Vec<(FuncId, Vec<FuncId>)> {
        std::mem::take(&mut self.direct)
    }

    /// Forget the clones that aren't `live`: they have no body any more.
    pub(crate) fn forget(&mut self, live: &[bool]) {
        let is_live = |f: &FuncId| live[f.0 as usize];
        self.made.retain(|(.., clone)| is_live(clone));
        self.applied.retain(|(clone, ..)| is_live(clone));
    }

    /// Redirect calls in `caller` that pass a pointer with known code to read-only params;
    /// returns whether any call changed.
    pub fn redirect_calls(
        &mut self,
        program: &mut Program,
        ro: &ReadOnly,
        caller: FuncId,
        facts: &Facts,
    ) -> bool {
        let mut pending = Vec::new();
        let changed = self.redirect_in(program, ro, caller, facts, &mut pending);
        while let Some(clone) = pending.pop() {
            // Every substitution the clone has, not only its newest one: a clone of a clone
            // (`sort(cmp, neg)`) passes both closures on to its recursive calls.
            let facts = Facts {
                pointers: self
                    .applied
                    .iter()
                    .filter(|(f, ..)| *f == clone)
                    .map(|(_, p, k)| (Local(*p as u32), k.clone()))
                    .collect(),
                ..Facts::default()
            };
            self.redirect_in(program, ro, clone, &facts, &mut pending);
        }
        changed
    }

    fn redirect_in(
        &mut self,
        program: &mut Program,
        ro: &ReadOnly,
        caller: FuncId,
        facts: &Facts,
        pending: &mut Vec<FuncId>,
    ) -> bool {
        let mut changed = false;
        for bi in 0..program.funcs[caller.0 as usize].blocks.len() {
            let term = &program.funcs[caller.0 as usize].blocks[bi].term;
            let Some((mut callee, candidates)) = specializable(term, ro, facts) else {
                continue;
            };
            // Every known closure argument in turn (`sort(cmp, neg)` passes two): each clone
            // specializes one more param of the previous one.
            for (param, known) in candidates {
                let Some(clone) = self.clone_for(program, callee, param, known, pending) else {
                    continue;
                };
                if clone != callee {
                    callee = clone;
                    let term = &mut program.funcs[caller.0 as usize].blocks[bi].term;
                    if let Terminator::Call { callee, .. } = term {
                        *callee = Callee::Func(clone);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// The function to call instead of `func` when param `param` points to `known`.
    fn clone_for(
        &mut self,
        program: &mut Program,
        func: FuncId,
        param: usize,
        known: Known,
        pending: &mut Vec<FuncId>,
    ) -> Option<FuncId> {
        if self
            .applied
            .iter()
            .any(|(f, p, k)| *f == func && *p == param && *k == known)
        {
            return Some(func);
        }
        if let Some(&(.., clone)) = self
            .made
            .iter()
            .find(|(f, p, k, _)| *f == func && *p == param && *k == known)
        {
            return Some(clone);
        }
        let original = program.funcs.get(func.0 as usize)?;
        // A declaration has no body to specialize (an `Import`, vir.rs invariant 11).
        if !original.has_body() {
            return None;
        }
        if self.count >= MAX_CLONES {
            return None;
        }
        let original = original.whole();
        if cost(&original) > MAX_CLONE_COST {
            return None;
        }
        let mut body = original.clone().into_owned();
        body.symbol = format!("{}$spec{}", original.symbol, self.count);
        body.linkage = Linkage::Internal;
        let facts = Facts {
            pointers: [(Local(param as u32), known.clone())].into_iter().collect(),
            ..Facts::default()
        };
        rewrite(&mut body, &facts);
        let clone = FuncId(program.funcs.len() as u32);
        program.funcs.push(body);
        let inherited: Vec<(usize, Known)> = self
            .applied
            .iter()
            .filter(|(f, ..)| *f == func)
            .map(|(_, p, k)| (*p, k.clone()))
            .collect();
        for (p, k) in inherited {
            self.applied.push((clone, p, k));
        }
        self.applied.push((clone, param, known.clone()));
        self.made.push((func, param, known, clone));
        self.count += 1;
        pending.push(clone);
        Some(clone)
    }
}

/// A direct call's callee and its arguments that pass a known-code pointer to a read-only
/// param: (param, fields), in argument order.
fn specializable(
    term: &Terminator,
    ro: &ReadOnly,
    facts: &Facts,
) -> Option<(FuncId, Vec<(usize, Known)>)> {
    let Terminator::Call {
        callee: Callee::Func(id),
        args,
        ..
    } = term
    else {
        return None;
    };
    let candidates = args
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let Operand::Copy(place) = a else {
                return None;
            };
            let known = facts
                .pointers
                .get(&place.local)
                .filter(|_| is_bare(a, place.local))?;
            (known.has_code() && ro.get(id.0 as usize, i)).then(|| (i, known.clone()))
        })
        .collect();
    Some((*id, candidates))
}
