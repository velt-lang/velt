//! Where a pass puts the initializations a function needs before anything reads a local: the
//! zero a still-read local gets once its dead `&x` is gone (`dce`), the zeros of the fields of a
//! split aggregate written in part (`sroa`), of an enum's split slots (`enum_sroa`), of a heap
//! object's split fields (`heap_sroa`).
//!
//! In most functions they go at the start of the entry block, which runs once per call. In a
//! poll function (`Function::is_poll`) the entry block runs on every poll, start and resume
//! alike, and dispatches on the frame's tag to the code after the suspension the poll resumes
//! (velt_vir `async_fn`). A large one (a generator walking a tree with `yield*`, an async
//! handler) can collect hundreds of such inits, and every resume paid for all of them, though a
//! resume reaches only the code after its suspension. There each init goes on the dispatch
//! edges from which a block that names the local can be reached, in a block of its own between
//! the switch and the edge's target: a target that a loop jumps back to does not run it again,
//! and an edge from which nothing names the local never assigns it.

use velt_vir::vir::{BasicBlock, BlockId, Function, Local, Stmt, Terminator};

use crate::srclocs::prepend_stmts;
use crate::visit::{stmt_places, successors, term_places};

/// Place `inits` (assignments, each into a local of its own place) where they run before any
/// read of their locals (module docs). Without a poll dispatch they go at the start of the entry
/// block, after the entry block is made fresh when `fresh` (a loop header must not run them
/// again).
pub(crate) fn add_entry_inits(func: &mut Function, inits: Vec<Stmt>, fresh: bool) {
    if inits.is_empty() {
        return;
    }
    if fresh {
        crate::noalias::fresh_entry(func);
    }
    let Some(edges) = dispatch_edges(func) else {
        prepend_stmts(func, 0, inits);
        return;
    };
    // Inits of locals the entry block names stay there, and so do the inits of the locals an
    // init that stays reads (a moving init reads nothing, so one round finds them all).
    let mut entry_names = block_names(&func.blocks[0]);
    for s in inits.iter().filter(|s| init_local(s).is_none()) {
        stmt_places(s, &mut |p, _| entry_names.push(p.local));
    }
    let mut in_entry = vec![];
    let mut sunk = vec![];
    for s in inits {
        match init_local(&s) {
            Some(l) if !entry_names.contains(&l) => sunk.push((l, s)),
            _ => in_entry.push(s),
        }
    }
    prepend_stmts(func, 0, in_entry);
    if sunk.is_empty() {
        return;
    }
    // One bit per local: several inits may write one local (fields of an aggregate), and each of
    // them goes where its local is named.
    let mut index: rustc_hash::FxHashMap<Local, usize> = rustc_hash::FxHashMap::default();
    for (l, _) in &sunk {
        let n = index.len();
        index.entry(*l).or_insert(n);
    }
    let words = index.len().div_ceil(64);
    // Per block: which of the sunk locals it names.
    let names: Vec<Vec<u64>> = func
        .blocks
        .iter()
        .map(|b| {
            let mut set = vec![0u64; words];
            for l in block_names(b) {
                if let Some(&i) = index.get(&l) {
                    set[i / 64] |= 1 << (i % 64);
                }
            }
            set
        })
        .collect();
    let mut targets: Vec<BlockId> = edges;
    targets.sort_by_key(|b| b.0);
    targets.dedup();
    let mut moved: Vec<(BlockId, BlockId)> = vec![];
    for t in targets {
        let need = reachable_names(func, t, &names, words);
        let stmts: Vec<Stmt> = sunk
            .iter()
            .filter(|(l, _)| {
                let i = index[l];
                need[i / 64] >> (i % 64) & 1 == 1
            })
            .map(|(_, s)| s.clone())
            .collect();
        if stmts.is_empty() {
            continue;
        }
        let new = BlockId(func.blocks.len() as u32);
        let n = stmts.len();
        func.blocks.push(BasicBlock {
            stmts,
            term: Terminator::Goto(t),
        });
        if !func.locs.is_empty() {
            func.locs.push(vec![None; n + 1]);
        }
        moved.push((t, new));
    }
    if let Terminator::Switch { cases, default, .. } = &mut func.blocks[0].term {
        let redirect = |b: &mut BlockId| {
            if let Some(&(_, new)) = moved.iter().find(|(t, _)| t == b) {
                *b = new;
            }
        };
        cases.iter_mut().for_each(|(_, b)| redirect(b));
        redirect(default);
    }
}

/// The local an init assigns, when it may move: one assignment into (a field of) a local of a
/// value that reads no place (a constant, an aggregate of constants). An init that reads a
/// local stays in the entry block, where that local is what it was before the move.
fn init_local(s: &Stmt) -> Option<Local> {
    let Stmt::Assign(p, _) = s else { return None };
    if crate::visit::derefs(p) {
        return None;
    }
    let mut reads = false;
    stmt_places(s, &mut |q, use_| {
        reads |= use_ != crate::visit::PlaceUse::Write || q != p
    });
    (!reads).then_some(p.local)
}

/// Every local block `b` names (read, written or addressed), statements and terminator.
fn block_names(b: &BasicBlock) -> Vec<Local> {
    let mut out = vec![];
    for s in &b.stmts {
        stmt_places(s, &mut |p, _| out.push(p.local));
    }
    term_places(&b.term, &mut |p, _| out.push(p.local));
    out
}

/// The targets of a poll function's dispatch: its entry block ends in a `switch` (on the
/// frame's tag) and nothing jumps back to it. `None` for any other function.
fn dispatch_edges(func: &Function) -> Option<Vec<BlockId>> {
    if !func.is_poll {
        return None;
    }
    let entry = func.blocks.first()?;
    let Terminator::Switch { .. } = &entry.term else {
        return None;
    };
    if func
        .blocks
        .iter()
        .any(|b| successors(&b.term).contains(&BlockId(0)))
    {
        return None;
    }
    Some(successors(&entry.term))
}

/// The union of `names` over the blocks reachable from `from` (`from` included).
fn reachable_names(func: &Function, from: BlockId, names: &[Vec<u64>], words: usize) -> Vec<u64> {
    let mut seen = vec![false; func.blocks.len()];
    let mut out = vec![0u64; words];
    let mut work = vec![from];
    seen[from.0 as usize] = true;
    while let Some(b) = work.pop() {
        for (o, w) in out.iter_mut().zip(&names[b.0 as usize]) {
            *o |= w;
        }
        for s in successors(&func.blocks[b.0 as usize].term) {
            if !std::mem::replace(&mut seen[s.0 as usize], true) {
                work.push(s);
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "entry_inits_tests.rs"]
mod tests;
