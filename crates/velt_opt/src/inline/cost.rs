//! What a function costs a caller that inlines it.

use velt_vir::vir::{Function, Stmt, Terminator};

use crate::visit::successors;

/// Size estimate: statements plus terminators.
pub(crate) fn cost(func: &Function) -> u64 {
    let stmts = func
        .blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .filter(|s| !matches!(s, Stmt::Nop))
        .count();
    (stmts + func.blocks.len()) as u64
}

/// `func`'s cleanup pads (vir.rs invariant 14): per block, whether only an unwind edge reaches it
/// and so it runs only while a panic unwinds through the frame. `None` without unwind edges (every
/// function of a program that doesn't catch).
pub(crate) fn pad_blocks(func: &Function) -> Option<Vec<bool>> {
    let unwind = |t: &Terminator| match t {
        Terminator::Call {
            unwind: Some(u), ..
        } => Some(u.0 as usize),
        _ => None,
    };
    let pads: Vec<usize> = func.blocks.iter().filter_map(|b| unwind(&b.term)).collect();
    if pads.is_empty() {
        return None;
    }
    // The blocks the entry reaches through normal edges; then, from the pads, those it doesn't.
    let n = func.blocks.len();
    let mut normal = vec![false; n];
    let mut work = vec![0];
    while let Some(b) = work.pop() {
        if b < n && !normal[b] {
            normal[b] = true;
            let t = &func.blocks[b].term;
            let u = unwind(t);
            work.extend(
                (successors(t).into_iter().map(|s| s.0 as usize)).filter(|s| Some(*s) != u),
            );
        }
    }
    let mut pad = vec![false; n];
    work = pads;
    while let Some(b) = work.pop() {
        if b < n && !normal[b] && !pad[b] {
            pad[b] = true;
            work.extend(
                successors(&func.blocks[b].term)
                    .into_iter()
                    .map(|s| s.0 as usize),
            );
        }
    }
    Some(pad)
}

/// [`cost`] without `func`'s cleanup pads ([`pad_blocks`]); a function without unwind edges has
/// its [`cost`].
pub(crate) fn hot_cost(func: &Function) -> u64 {
    let Some(pad) = pad_blocks(func) else {
        return cost(func);
    };
    let hot = (func.blocks.iter().zip(&pad)).filter(|(_, p)| !**p);
    let stmts: usize = (hot.clone())
        .map(|(b, _)| b.stmts.iter().filter(|s| !matches!(s, Stmt::Nop)).count())
        .sum();
    (stmts + hot.count()) as u64
}
