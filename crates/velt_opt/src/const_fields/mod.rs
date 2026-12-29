//! Constant aggregate fields: propagates fields of aggregate locals that always hold the same
//! constant (typically the code pointer of a closure `{ code, env }`) into the reads of those
//! fields — directly and through read-only pointers — and specializes callees that receive
//! such a pointer. Afterwards constfold turns the indirect closure calls into direct calls,
//! which the inliner can then inline.
//!
//! - `readonly`: which pointer params / locals are only read through (whole program).
//! - `fields`: per-function constant-field analysis and the read rewrite.
//! - `specialize`: cloning callees for known closure arguments.

mod fields;
mod readonly;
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
        let packed = match whole {
            Cow::Owned(whole) => Some(std::mem::replace(&mut program.funcs[fi], whole)),
            Cow::Borrowed(_) => None,
        };
        let mut changes = fields::rewrite(&mut program.funcs[fi], &facts);
        changes |= specs.redirect_calls(program, &ro, FuncId(fi as u32), &facts);
        match packed {
            Some(_) if changes => away.put(program, FuncId(fi as u32)),
            // As it was: no need to write it again.
            Some(packed) => program.funcs[fi] = packed,
            None => {}
        }
        changed |= changes;
    }
    away.finish(program);
    changed
}

#[cfg(test)]
mod tests;
