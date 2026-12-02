//! Slots of which a lane alone is written. LLVM's scalar replacement makes one value of each
//! chunk of a slot, and of a store of one lane a load, an insert and a store of that value.
//! When that is the first store, the load has no store in front of it, so LLVM promotes the
//! value the general way, which for each load looks through its block from the start:
//! quadratic in a function with thousands of such slots. A store of poison to every chunk at
//! function entry is in front of every load, and gone once the value is promoted.
//!
//! A struct local's own memory has no vector accesses (`emit`): LLVM drops a store of poison
//! before it inlines the calls that write such a local, so the store would not help there.

use velt_vir::vir::{Function, Local, Place, Stmt, Terminator, Ty};

use super::places::behind_pointer;
use super::{LaneOp, Lanes, Run, Vector};

/// The stores: each a run without operands, to a slot.
pub(super) fn stores(func: &Function, lanes: &Lanes, covered: &[Vec<bool>]) -> Vec<Run> {
    let alone = written_alone(func, covered);
    let slots = &lanes.slots;
    let mut slot = vec![false; slots.list.len()];
    for (of, _) in slots.of.iter().zip(&alone).filter(|(_, &a)| a) {
        if let Some((s, _)) = of {
            slot[*s as usize] = true;
        }
    }
    (slots.list.iter().enumerate())
        .filter(|(s, _)| slot[*s])
        .map(|(s, &(ty, width))| store(Vector::Slot(s as u32), ty, width))
        .collect()
}

fn store(dest: Vector, ty: Ty, width: usize) -> Run {
    Run {
        start: 0,
        len: 0,
        width,
        ty,
        op: LaneOp::Copy,
        args: Vec::new(),
        dest,
        scalars: Vec::new(),
    }
}

/// Per local: it, or a part of its own memory, is written by a param, a call or a statement in
/// no run.
fn written_alone(func: &Function, covered: &[Vec<bool>]) -> Vec<bool> {
    let mut alone = vec![false; func.locals.len()];
    alone[..func.params.len()].fill(true);
    let mut write = |p: &Place| {
        let Local(l) = p.local;
        alone[l as usize] |= !behind_pointer(p);
    };
    for (block, covered) in func.blocks.iter().zip(covered) {
        for (s, &in_run) in block.stmts.iter().zip(covered) {
            if let (Stmt::Assign(d, _), false) = (s, in_run) {
                write(d);
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            write(d);
        }
    }
    alone
}
