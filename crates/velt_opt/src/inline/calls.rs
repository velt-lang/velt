//! What the inliner asks of a function's calls: whose code it is, which calls could be inlined and
//! which blocks run in a loop.

use velt_vir::vir::{Callee, FuncId, Function, Program, Terminator};

use super::{splice, GENERATED_STD};
use crate::scc::on_cycle;
use crate::visit::successors;

/// Whether `func` is the standard library's (its C exports too: `std_sched_worker` and the other
/// threads' entries are `@cExport("std_…")`) or generated glue (`_G…`: drop, clone, the closures'
/// environments), not the program's own code: a call of it past `SHARE_COST` counts in no
/// caller's share ([`super::wants`]).
pub(super) fn library(func: &Function) -> bool {
    let s = &func.symbol;
    ["_V3std", GENERATED_STD, "std_", "_G"]
        .iter()
        .any(|p| s.starts_with(p))
}

/// The direct calls in `func` that could be inlined into it (as [`super::inline_into`] filters them), with
/// their blocks.
pub(super) fn calls<'a>(
    program: &'a Program,
    func: &'a Function,
) -> impl Iterator<Item = (FuncId, usize)> + 'a {
    (func.blocks.iter().enumerate()).filter_map(move |(bi, block)| {
        let Terminator::Call {
            callee: Callee::Func(callee),
            args,
            ..
        } = &block.term
        else {
            return None;
        };
        let target = program.funcs.get(callee.0 as usize)?;
        let gated_elsewhere = !target.target.is_empty() && target.target != func.target;
        (splice::arity_matches(args, target) && !gated_elsewhere).then_some((*callee, bi))
    })
}

/// Per block of `func`: whether it lies on a cycle of the control-flow graph (in a loop).
pub(super) fn loop_blocks(func: &Function) -> Vec<bool> {
    let edges: Vec<Vec<usize>> = func
        .blocks
        .iter()
        .map(|b| successors(&b.term).iter().map(|s| s.0 as usize).collect())
        .collect();
    on_cycle(&edges)
}
