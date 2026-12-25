//! Tests a switch has decided: a case block of `switch P` that jumps to a block testing `P`
//! again (`c = P == k; branch c`, or `switch P`) gets a copy of that block's statements and
//! jumps where the test would go.
//!
//! An inlined function that switches on a union's tag returns to its caller, which then tests
//! the same tag (`total += area(s); if (s.kind === "empty") empties += 1`). Every case runs the
//! test, though each already knows its answer. LLVM's jump threading finds that only while the
//! test is still a branch: a counter whose step is an integer add gets if-converted first
//! (`sete` + `add`, #4316), and the test then runs in every iteration. Threaded here, each
//! case goes on its own way and the test is gone, whatever the counter's type.
//!
//! The case block must be reached from the switch only, by one case. Nothing from the switch to
//! the test may change `P`: no write through a pointer, no copy or fill of memory, no write to
//! a local whose address is taken or to `P`'s own local (its pointer); calls end blocks, so
//! there are none in between. The joining block has at most [`MAX_COPIED`] statements before the
//! test, and its test's result is read by the branch only.

use velt_vir::vir::{
    BinOp, BlockId, Const, Function, Local, Operand, Place, Rvalue, SrcLoc, Stmt, Terminator,
};

use crate::locals::Usage;
use crate::srclocs::push_stmt;
use crate::visit::{derefs, successors};

/// The most statements a joining block may have in front of its test (each case gets a copy).
const MAX_COPIED: usize = 8;

/// Thread every case block into the target its switch decides; returns whether any was.
pub(crate) fn run(func: &mut Function) -> bool {
    let mut preds = vec![0u32; func.blocks.len()];
    for b in &func.blocks {
        for s in successors(&b.term) {
            preds[s.0 as usize] += 1;
        }
    }
    let usage = Usage::of(func);
    let mut changed = false;
    for s in 0..func.blocks.len() {
        let Terminator::Switch {
            value: Operand::Copy(place),
            cases,
            ..
        } = &func.blocks[s].term
        else {
            continue;
        };
        let (place, cases) = (place.clone(), cases.clone());
        for &(v, case) in &cases {
            let c = case.0 as usize;
            // One edge in: not another case's or the default's too (each is an edge), nor a
            // jump from elsewhere.
            if c == s || preds[c] != 1 {
                continue;
            }
            let Terminator::Goto(join) = func.blocks[c].term else {
                continue;
            };
            if join == case || join.0 as usize == s {
                continue;
            }
            let Some((copied, target)) = decided(func, &usage, join, &place, v) else {
                continue;
            };
            let kept = |st: &Stmt| keeps(&usage, &place, st);
            if !func.blocks[c].stmts.iter().all(kept) {
                continue;
            }
            // Each copy keeps the location of the statement it copies (`func.locs`, vir.rs
            // invariant 8: one per statement, then the terminator's).
            let at: Vec<Option<SrcLoc>> = match func.locs.get(join.0 as usize) {
                Some(locs) => (0..copied.len())
                    .map(|i| locs.get(i).copied().flatten())
                    .collect(),
                None => vec![],
            };
            for (i, st) in copied.into_iter().enumerate() {
                push_stmt(func, c, st, at.get(i).copied().flatten());
            }
            func.blocks[c].term = Terminator::Goto(target);
            changed = true;
        }
    }
    changed
}

/// What block `join` does when `place` holds `v`: its statements before the test, and where its
/// test goes; `None` when it is no such test or may change `place` first.
fn decided(
    func: &Function,
    usage: &Usage,
    join: BlockId,
    place: &Place,
    v: i128,
) -> Option<(Vec<Stmt>, BlockId)> {
    let block = &func.blocks[join.0 as usize];
    let reads = |op: &Operand| matches!(op, Operand::Copy(p) if p == place);
    let (prefix, target) = match &block.term {
        Terminator::Switch {
            value,
            cases,
            default,
        } if reads(value) => {
            let to = cases
                .iter()
                .find(|(k, _)| *k == v)
                .map_or(*default, |(_, b)| *b);
            (&block.stmts[..], to)
        }
        Terminator::Branch { cond, then, els } => {
            let (last, prefix) = block.stmts.split_last()?;
            let Stmt::Assign(c, Rvalue::Binary(op @ (BinOp::Eq | BinOp::Ne), l, r)) = last else {
                return None;
            };
            let once = usage.is_register(c.local) && usage.get(c.local).reads == 1;
            if !c.proj.is_empty() || !copies_local(cond, c.local) || !once {
                return None;
            }
            let k = match (l, r) {
                (a, Operand::Const(Const::Int(k), _)) | (Operand::Const(Const::Int(k), _), a)
                    if reads(a) =>
                {
                    k.get()
                }
                _ => return None,
            };
            let to = if (v == k) == (*op == BinOp::Eq) {
                *then
            } else {
                *els
            };
            (prefix, to)
        }
        _ => return None,
    };
    let still = prefix.iter().all(|s| keeps(usage, place, s));
    (still && prefix.len() <= MAX_COPIED).then(|| (prefix.to_vec(), target))
}

/// Whether `op` is a copy of the whole local `l`.
fn copies_local(op: &Operand, l: Local) -> bool {
    matches!(op, Operand::Copy(p) if p.proj.is_empty() && p.local == l)
}

/// Whether statement `s` leaves `place` as it was.
fn keeps(usage: &Usage, place: &Place, s: &Stmt) -> bool {
    match s {
        Stmt::Assign(d, _) => {
            let local = usage.get(d.local);
            !derefs(d) && !local.address_taken && d.local != place.local
        }
        Stmt::Nop => true,
        Stmt::MemCopy { .. } | Stmt::MemCopyDyn { .. } | Stmt::MemSet { .. } => false,
    }
}

#[cfg(test)]
mod tests;
