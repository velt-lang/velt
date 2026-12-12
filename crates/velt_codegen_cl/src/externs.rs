//! Which of a program's externs its code uses. The optimizer leaves some behind: the allocator's,
//! which std's heap hooks take the place of (velt_opt `heap_calls`).

use velt_vir::fingerprint::operands;
use velt_vir::vir::{Callee, Const, ExternId, Operand, Program, Terminator};

/// For each extern of `program`: whether a function calls it or takes its address, or a static
/// holds it.
pub(crate) fn used(program: &Program) -> Vec<bool> {
    let mut used = vec![false; program.externs.len()];
    let mut mark = |id: &ExternId| {
        if let Some(u) = used.get_mut(id.0 as usize) {
            *u = true;
        }
    };
    for f in &program.funcs {
        for block in &f.blocks {
            if let Terminator::Call {
                callee: Callee::Extern(id),
                ..
            } = &block.term
            {
                mark(id);
            }
        }
        for operand in operands(f) {
            if let Operand::Const(Const::Extern(id), _) = operand {
                mark(id);
            }
        }
    }
    for (_, target) in program.statics.iter().flat_map(|s| &s.relocs) {
        if let Const::Extern(id) = target {
            mark(id);
        }
    }
    used
}
