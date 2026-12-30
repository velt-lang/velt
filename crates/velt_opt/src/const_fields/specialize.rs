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

use velt_vir::vir::{Callee, FuncId, Linkage, Local, Operand, Program, Terminator};

use super::fields::{rewrite, Facts, Known};
use super::readonly::{is_bare, ReadOnly};
use crate::inline::cost;

/// Callees bigger than this are not cloned (keeps code growth bounded).
const MAX_CLONE_COST: u64 = 6_000;
/// Clones made per optimization run at most.
const MAX_CLONES: usize = 64;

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
}

impl Specializations {
    /// The clones there are, each with the function it was made of, in the order they were made.
    pub(crate) fn clones(&self) -> impl Iterator<Item = (FuncId, FuncId)> + '_ {
        self.made
            .iter()
            .map(|(original, .., clone)| (*original, *clone))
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
