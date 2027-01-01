//! Constant aggregate fields: propagates fields of aggregate locals that always hold the same
//! constant (typically the code pointer of a closure `{ code, env }`) into the reads of those
//! fields — directly and through read-only pointers — and specializes callees that receive
//! such a pointer. Afterwards constfold turns the indirect closure calls into direct calls,
//! which the inliner can then inline.
//!
//! - `readonly`: which pointer params / locals are only read through (whole program).
//! - `fields`: per-function constant-field analysis and the read rewrite.
//! - `specialize`: cloning callees for known closure arguments.
//! - `slots`, `slot_reads`: the functions that module constants hold and what those captured, and
//!   the calls of them made direct.

mod fields;
mod readonly;
mod slot_envs;
mod slot_reads;
mod slots;
mod specialize;

use std::borrow::Cow;

use velt_vir::vir::{FuncId, Program};

use crate::away::Away;
pub(crate) use fields::has_constant_fields;
pub(crate) use readonly::Reads;
pub(crate) use specialize::Specializations;

/// Run over the whole program; returns whether anything changed. Functions put away (`away`) stay so.
pub(crate) fn run(program: &mut Program, specs: &mut Specializations, away: &mut Away) -> bool {
    let ro = readonly::ReadOnly::of(program, away);
    let mut changed = false;
    // Clones appended during the loop are already rewritten when they are made.
    let count = program.funcs.len();
    for fi in 0..count {
        if away.no_constant_fields(fi) {
            continue;
        }
        // A copy of one that is put away: in most there is nothing to change.
        let whole = program.funcs[fi].whole();
        let facts = fields::analyze(&program.aggs, &whole, &ro);
        if facts.is_empty() {
            continue;
        }
        let taken_out = match whole {
            Cow::Owned(whole) => Some(whole),
            Cow::Borrowed(_) => None,
        };
        let was_away = taken_out.is_some();
        if let Some(whole) = taken_out {
            program.funcs[fi] = whole;
        }
        changed |= fields::rewrite(&mut program.funcs[fi], &facts);
        changed |= specs.redirect_calls(program, &ro, FuncId(fi as u32), &facts);
        if was_away {
            away.put(program, FuncId(fi as u32));
        }
    }
    away.finish(program);
    // After the rest: a copy made here has the calls of the functions it was made for through
    // constants, which `constfold` makes direct.
    changed |= slot_reads::run(program, specs, &ro, away);
    changed
}

#[cfg(test)]
mod slots_tests;
#[cfg(test)]
mod tests;
