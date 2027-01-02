//! The control-flow facts the liveness walks use.

use crate::vir::{self, Terminator};

pub(super) struct Cfg {
    pub(super) succs: Vec<Vec<u32>>,
    pub(super) preds: Vec<Vec<u32>>,
    /// The blocks in reverse postorder from the entry, then the ones it does not reach.
    pub(super) order: Vec<u32>,
    /// Per block: its position in `order` plus 2, or 1 when the entry does not reach it.
    pub(super) num: Vec<u32>,
    /// Per block: the largest `num` of a block with a path of one edge or more to it (0 for
    /// none). Some block numbered `n` or more reaches `b` if `reached_from[b] >= n`.
    pub(super) reached_from: Vec<u32>,
    /// Per block: where its call goes that unwinds.
    pub(super) pads: Vec<Option<u32>>,
}

impl Cfg {
    pub(super) fn new(function: &vir::Function) -> Cfg {
        let nb = function.blocks.len();
        let succs: Vec<Vec<u32>> = function
            .blocks
            .iter()
            .map(|b| {
                let mut s = successors(&b.term);
                s.retain(|&x| (x as usize) < nb);
                s
            })
            .collect();
        let mut preds: Vec<Vec<u32>> = vec![Vec::new(); nb];
        for (b, ss) in succs.iter().enumerate() {
            for &s in ss {
                preds[s as usize].push(b as u32);
            }
        }
        let mut num = vec![1u32; nb];
        let mut order = ways_out_last(&succs, postorder(&succs));
        order.reverse();
        for (i, &b) in order.iter().enumerate() {
            num[b as usize] = i as u32 + 2;
        }
        order.extend((0..nb as u32).filter(|&b| num[b as usize] == 1));
        // A forward pass per loop nesting level (maxima travel back edges one per pass).
        let mut reached_from = vec![0u32; nb];
        loop {
            let mut changed = false;
            for &b in &order {
                let mut m = reached_from[b as usize];
                for &p in &preds[b as usize] {
                    m = m.max(num[p as usize]).max(reached_from[p as usize]);
                }
                if m != reached_from[b as usize] {
                    reached_from[b as usize] = m;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        Cfg {
            succs,
            preds,
            order,
            num,
            reached_from,
            pads: function.blocks.iter().map(|b| pad(&b.term)).collect(),
        }
    }
}

impl Cfg {
    /// Per block, whether it is on a cycle: comes round again. (`reached_from` alone says it of a way
    /// out of a loop too, which stands in the order among the loop's blocks.)
    pub(super) fn on_cycles(&self) -> Vec<bool> {
        // Strongly connected parts: backwards from each block, in reverse postorder, over the blocks
        // no part has yet.
        let reached = |b: u32| self.num[b as usize] >= 2;
        let mut taken = vec![false; self.succs.len()];
        let mut cyclic = vec![false; self.succs.len()];
        for &first in self.order.iter().filter(|&&b| reached(b)) {
            if std::mem::replace(&mut taken[first as usize], true) {
                continue;
            }
            let mut part = vec![first];
            let mut at = 0;
            while let Some(&b) = part.get(at) {
                at += 1;
                for &p in &self.preds[b as usize] {
                    if reached(p) && !std::mem::replace(&mut taken[p as usize], true) {
                        part.push(p);
                    }
                }
            }
            if part.len() > 1 || self.succs[first as usize].contains(&first) {
                part.iter().for_each(|&b| cyclic[b as usize] = true);
            }
        }
        cyclic
    }
}

/// The blocks the entry reaches, each after the blocks it goes to (back edges aside), whose
/// successors are visited in the order `succs` has them.
fn postorder(succs: &[Vec<u32>]) -> Vec<u32> {
    let mut order = Vec::with_capacity(succs.len());
    let mut seen = vec![false; succs.len()];
    let mut stack = vec![];
    if !succs.is_empty() {
        seen[0] = true;
        stack.push((0u32, 0usize));
    }
    while let Some(top) = stack.last_mut() {
        let (b, next) = *top;
        if let Some(&s) = succs[b as usize].get(next) {
            top.1 += 1;
            if !seen[s as usize] {
                seen[s as usize] = true;
                stack.push((s, 0));
            }
        } else {
            order.push(b);
            stack.pop();
        }
    }
    order
}

/// How many blocks a way out of the function has at most ([`ways_out_last`]).
const WAY_OUT: u32 = 64;

/// A postorder where, of the ways on from a block, one that soon leaves the function is visited
/// last, so that reversed it follows the block at once. A way out (a callee's error handed on, a
/// check's report) may be either successor; behind all that the other way does, it would stretch
/// the range of what it reads over the rest of the function, and no two calls' results could share
/// a slot. A way that comes to a jump back is none, however short: the rest of a loop's body.
fn ways_out_last(succs: &[Vec<u32>], first: Vec<u32>) -> Vec<u32> {
    // The most blocks on a way from each to an end; 0 for those not come to yet, which a jump
    // back goes to, and past `WAY_OUT` for those that come to one.
    let mut height = vec![0u32; succs.len()];
    for &b in &first {
        let tall = |&s: &u32| match height[s as usize] {
            0 => WAY_OUT,
            h => h.min(WAY_OUT),
        };
        height[b as usize] = succs[b as usize].iter().map(tall).max().unwrap_or(0) + 1;
    }
    let mut sorted = succs.to_vec();
    for s in sorted.iter_mut().filter(|s| s.len() > 1) {
        // The others keep their order.
        s.sort_by_key(|&b| std::cmp::Reverse(height[b as usize]));
    }
    postorder(&sorted)
}

fn pad(t: &Terminator) -> Option<u32> {
    match t {
        Terminator::Call { unwind, .. } => unwind.map(|pad| pad.0),
        _ => None,
    }
}

/// The blocks `t` can go to.
fn successors(t: &Terminator) -> Vec<u32> {
    match t {
        Terminator::Goto(b) => vec![b.0],
        Terminator::Branch { then, els, .. } => vec![then.0, els.0],
        Terminator::Switch { cases, default, .. } => {
            let mut v: Vec<u32> = cases.iter().map(|(_, b)| b.0).collect();
            v.push(default.0);
            v
        }
        Terminator::Call { next, unwind, .. } => match unwind {
            Some(pad) => vec![next.0, pad.0],
            None => vec![next.0],
        },
        Terminator::Return(_) | Terminator::Unreachable => vec![],
    }
}
