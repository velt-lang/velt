//! Which functions a frame that runs may call again and again: those a function calls in a loop, by name.
//!
//! A frame of an earlier version goes on calling what it called, by the slots it was compiled with. Where the edit
//! gives a function a slot of its own ([`super::left`]) that is the function as it was: right for the call under way,
//! which ends with it. A loop that never ends (`while (true) { step(); await sleep(10); }`, a server's, a game's) would
//! go on so for good, and no edit of `step` would show from then on, with nothing said. So such a function gets no
//! slot of its own, and the program restarts.
//!
//! The step of an async function or a generator leaves where it waits or yields. It notes in its state where it goes
//! on, which the switch it begins with goes by: that way round belongs to its loops too.

use rustc_hash::{FxHashSet, FxHasher};
use std::hash::{Hash, Hasher};
use velt_vir::vir::{
    BasicBlock, Callee, Const, Function, Operand, Program, Proj, Rvalue, Stmt, Terminator,
};

/// What stands for a function's name.
pub(super) fn print(key: &str) -> u64 {
    let mut h = FxHasher::default();
    key.hash(&mut h);
    h.finish()
}

/// The functions `func` calls by name in a loop.
pub(super) fn called_again(program: &Program, func: &Function) -> Box<[u64]> {
    let called = |b: &BasicBlock| match &b.term {
        Terminator::Call {
            callee: Callee::Func(f),
            ..
        } => Some(print(&program.funcs[f.0 as usize].symbol)),
        _ => None,
    };
    if !func.blocks.iter().any(|b| called(b).is_some()) {
        return Box::default();
    }
    let mut next: Vec<Vec<u32>> = func.blocks.iter().map(|b| successors(&b.term)).collect();
    if func.is_poll {
        for (b, next) in func.blocks.iter().zip(&mut next) {
            next.extend(goes_on_at(func, b));
        }
    }
    let back = |(i, next): (usize, &Vec<u32>)| next.iter().any(|&s| s as usize <= i);
    if !next.iter().enumerate().any(back) {
        return Box::default();
    }
    let again = in_loops(&next);
    let calls = func.blocks.iter().zip(again).filter(|(_, again)| *again);
    let calls: FxHashSet<u64> = calls.filter_map(|(b, _)| called(b)).collect();
    let mut calls: Vec<u64> = calls.into_iter().collect();
    calls.sort_unstable();
    calls.into()
}

/// Where the step `func` goes on after it left by block `b`: the state's first word says it.
fn goes_on_at(func: &Function, b: &BasicBlock) -> Option<u32> {
    let (Terminator::Return(_), Terminator::Switch { cases, .. }) =
        (&b.term, &func.blocks.first()?.term)
    else {
        return None;
    };
    let noted = b.stmts.iter().rev().find_map(|s| match s {
        Stmt::Assign(to, Rvalue::Use(Operand::Const(Const::Int(k), _)))
            if to.local.0 == 0 && matches!(to.proj[..], [Proj::Deref(_), Proj::Field(0)]) =>
        {
            Some(k.get())
        }
        _ => None,
    })?;
    cases.iter().find(|c| c.0 == noted).map(|c| c.1 .0)
}

fn successors(t: &Terminator) -> Vec<u32> {
    match t {
        Terminator::Goto(b) => vec![b.0],
        Terminator::Branch { then, els, .. } => vec![then.0, els.0],
        Terminator::Switch { cases, default, .. } => {
            cases.iter().map(|c| c.1 .0).chain([default.0]).collect()
        }
        Terminator::Call { next, unwind, .. } => {
            [*next].iter().chain(unwind).map(|b| b.0).collect()
        }
        Terminator::Return(_) | Terminator::Unreachable => vec![],
    }
}

/// Of each block: can it be reached from itself? (The strongly connected components, Tarjan's way.)
fn in_loops(next: &[Vec<u32>]) -> Vec<bool> {
    let n = next.len();
    let (mut order, mut low) = (vec![0u32; n], vec![0u32; n]);
    let (mut open, mut again) = (vec![false; n], vec![false; n]);
    let (mut stack, mut count) = (vec![], 0u32);
    for start in 0..n {
        if order[start] != 0 {
            continue;
        }
        // A block and how many of its successors were gone into.
        let mut path = vec![(start, 0usize)];
        while let Some((b, at)) = path.pop() {
            if at == 0 {
                count += 1;
                (order[b], low[b]) = (count, count);
                open[b] = true;
                stack.push(b);
            } else {
                low[b] = low[b].min(low[next[b][at - 1] as usize]);
            }
            let mut at = at;
            let mut inner = None;
            while let Some(&s) = next[b].get(at) {
                let s = s as usize;
                at += 1;
                again[b] |= s == b;
                if order[s] == 0 {
                    inner = Some(s);
                    break;
                }
                if open[s] {
                    low[b] = low[b].min(order[s]);
                }
            }
            if let Some(s) = inner {
                path.push((b, at));
                path.push((s, 0));
                continue;
            }
            if low[b] != order[b] {
                continue;
            }
            let from = stack.iter().rposition(|&x| x == b).unwrap_or_default();
            let several = stack.len() - from > 1;
            for x in stack.drain(from..) {
                open[x] = false;
                again[x] |= several;
            }
        }
    }
    again
}
