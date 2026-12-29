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
        let was_away = program.funcs[fi].is_packed();
        program.funcs[fi].unpack();
        let facts = fields::analyze(&program.aggs, &program.funcs[fi], &ro);
        changed |= fields::rewrite(&mut program.funcs[fi], &facts);
        changed |= specs.redirect_calls(program, &ro, FuncId(fi as u32), &facts);
        if was_away {
            away.put(program, FuncId(fi as u32));
        }
    }
    away.finish(program);
    changed
}

#[cfg(test)]
mod tests;
