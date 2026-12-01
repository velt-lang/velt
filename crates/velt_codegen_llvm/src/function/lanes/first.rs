//! Vectors of which a lane alone is written. LLVM's scalar replacement makes one value of each
//! chunk of a slot, or of a struct local with vector accesses, and of a store of one lane a
//! load, an insert and a store of that value. When that is the first store, the load has no
//! store in front of it, so LLVM promotes the value the general way, which for each load looks
//! through its block from the start: quadratic in a function with thousands of such structs.
//! A store of poison to every chunk at function entry is in front of every load, and gone once
//! the value is promoted.

use velt_vir::vir::{Function, Local, Place, Proj, Stmt, Terminator, Ty};

use super::{LaneOp, Lanes, Run, Vector};

/// The stores: each a run without operands, to a slot or to lanes of a local.
pub(super) fn stores(
    func: &Function,
    lanes: &Lanes,
    covered: &[Vec<bool>],
    taken: &[bool],
) -> Vec<Run> {
    let alone = written_alone(func, covered);
    let slots = &lanes.slots;
    let mut slot = vec![false; slots.list.len()];
    for (of, _) in slots.of.iter().zip(&alone).filter(|(_, &a)| a) {
        if let Some((s, _)) = of {
            slot[*s as usize] = true;
        }
    }
    let mut out: Vec<Run> = (slots.list.iter().enumerate())
        .filter(|(s, _)| slot[*s])
        .map(|(s, &(ty, width))| store(Vector::Slot(s as u32), ty, width))
        .collect();
    // Per local, its vectors so far.
    let mut seen: Vec<Vec<(&Place, usize)>> = vec![Vec::new(); func.locals.len()];
    for run in lanes.runs.iter().flatten() {
        for v in run.args.iter().chain([&run.dest]) {
            let Vector::Mem(p) = v else { continue };
            let l = p.local.0 as usize;
            if behind_pointer(p) || !alone[l] || taken[l] || seen[l].contains(&(p, run.width)) {
                continue;
            }
            seen[l].push((p, run.width));
            out.push(store(v.clone(), run.ty, run.width));
        }
    }
    out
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

fn behind_pointer(p: &Place) -> bool {
    p.proj.iter().any(|x| matches!(x, Proj::Deref(_)))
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
