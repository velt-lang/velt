//! `dropped_zeros`' liveness: per chunk of candidates, a backward worklist over bit sets that
//! touches only the blocks where the chunk's candidates matter.
//!
//! A candidate only matters where a path from one of its zero stores can reach: the zero store
//! is dead when no such path uses it. Numbering the blocks in reverse postorder, an edge that
//! does not raise the number (a loop's back edge) is the only way back, so every block such a
//! path reaches has a number at least the candidate's floor ([`Cfg::floor`]: the lowest number of
//! its zero stores, lowered through those edges to a fixed point). The liveness keeps no bit of a
//! candidate below its floor, starts from the blocks that name a candidate above it, keeps sets
//! only for the blocks it reaches, and decides only the blocks with the chunk's zero stores.

use std::collections::VecDeque;

use velt_vir::vir::{Function, Local, Operand, Rvalue, Stmt, Terminator};

use crate::visit::{stmt_operands, successors, term_operands};

/// No slot, no index.
pub(super) const NONE: u32 = u32::MAX;

/// The function's blocks: successors, predecessors, postorder (the order the worklist starts
/// in), each block's number in reverse postorder, and the lowest number reachable back from each
/// number through the edges that do not raise it (`back`).
pub(super) struct Cfg {
    succs: Vec<Vec<usize>>,
    preds: Vec<Vec<usize>>,
    /// Each block's place in postorder.
    pos: Vec<u32>,
    /// Each block's number in reverse postorder.
    pub(super) rpo: Vec<u32>,
    /// At number `p`: the lowest target of an edge that does not raise the number, from a block
    /// numbered `p` or higher (`u32::MAX`: none).
    back: Vec<u32>,
}

impl Cfg {
    pub(super) fn of(func: &Function) -> Cfg {
        let nb = func.blocks.len();
        let succs: Vec<Vec<usize>> = (func.blocks.iter())
            .map(|b| {
                successors(&b.term)
                    .into_iter()
                    .map(|n| n.0 as usize)
                    .collect()
            })
            .collect();
        let mut preds = vec![vec![]; nb];
        for (b, ns) in succs.iter().enumerate() {
            for &n in ns {
                preds[n].push(b);
            }
        }
        let order = postorder(&succs);
        let mut pos = vec![0u32; nb];
        let mut rpo = vec![0u32; nb];
        for (i, &b) in order.iter().enumerate() {
            pos[b] = i as u32;
            rpo[b] = (nb - 1 - i) as u32;
        }
        let mut back = vec![u32::MAX; nb];
        for (b, ns) in succs.iter().enumerate() {
            for &n in ns {
                if rpo[n] <= rpo[b] {
                    let at = &mut back[rpo[b] as usize];
                    *at = (*at).min(rpo[n]);
                }
            }
        }
        for p in (0..nb.saturating_sub(1)).rev() {
            back[p] = back[p].min(back[p + 1]);
        }
        Cfg {
            succs,
            preds,
            pos,
            rpo,
            back,
        }
    }

    /// The lowest number a path from a block numbered `from` or higher can reach.
    pub(super) fn floor(&self, from: u32) -> u32 {
        let mut f = from;
        while let Some(&b) = self.back.get(f as usize) {
            if b >= f {
                break;
            }
            f = b;
        }
        f
    }
}

/// Buffers kept across chunks, each reset only where a chunk wrote it.
pub(super) struct Scratch {
    /// Per block: its live-in set's slot in `slab`, or `NONE` (the empty set).
    slot: Vec<u32>,
    slab: Vec<u64>,
    /// The blocks given a slot in this chunk.
    slotted: Vec<usize>,
    queued: Vec<bool>,
    /// Per block: its statements' range in the chunk's `rel` (`NONE`: none).
    rel_from: Vec<u32>,
    rel_to: Vec<u32>,
    zeros: Vec<u64>,
    cur: Vec<u64>,
}

impl Scratch {
    pub(super) fn new(nb: usize) -> Scratch {
        Scratch {
            slot: vec![NONE; nb],
            slab: vec![],
            slotted: vec![],
            queued: vec![false; nb],
            rel_from: vec![NONE; nb],
            rel_to: vec![NONE; nb],
            zeros: vec![],
            cur: vec![],
        }
    }
}

/// One chunk's liveness: candidate `idx[l]` is live at a point when a path from there uses `l`
/// before assigning the whole of it.
pub(super) struct Live<'a> {
    pub(super) func: &'a Function,
    pub(super) cfg: &'a Cfg,
    /// Per local: its index among the chunk's candidates, or `NONE`.
    pub(super) idx: &'a [u32],
    /// Per local: the chunk's candidates it may point to.
    pub(super) ptr_to: &'a [Vec<u32>],
    /// Per candidate, ascending: its floor (candidates are indexed in that order).
    pub(super) floors: &'a [u32],
    /// The statements (block, index) that name a candidate or a pointer to one, sorted: the
    /// only ones a visit steps through (any other changes no bit of the chunk).
    pub(super) rel: &'a [(u32, u32)],
    /// The words of a set.
    pub(super) words: usize,
}

impl Live<'_> {
    /// Runs the worklist from the blocks in `seeds`, then records the dead zero stores of the
    /// blocks in `zero_blocks` (each once). Returns the work done: the seeds, the blocks and
    /// statements of each visit and decision, the set words allocated. `Err` with the work done
    /// so far, deciding nothing, when the whole would pass `budget`.
    pub(super) fn decide(
        &self,
        st: &mut Scratch,
        seeds: &mut Vec<usize>,
        zero_blocks: &[usize],
        budget: usize,
        dead: &mut Vec<(usize, usize)>,
    ) -> Result<usize, usize> {
        let w = self.words;
        st.zeros.clear();
        st.zeros.resize(w, 0);
        st.cur.clear();
        st.cur.resize(w, 0);
        let mut cur = std::mem::take(&mut st.cur);
        for (k, &(b, _)) in self.rel.iter().enumerate() {
            let b = b as usize;
            if st.rel_from[b] == NONE {
                st.rel_from[b] = k as u32;
            }
            st.rel_to[b] = k as u32 + 1;
        }
        // The decisions come last, but their cost is known now: kept out of the budget's rest.
        let decisions: usize = zero_blocks.iter().map(|&b| self.cost(st, b)).sum();
        seeds.retain(|&b| !std::mem::replace(&mut st.queued[b], true));
        seeds.sort_unstable_by_key(|&b| self.cfg.pos[b]);
        let mut work: VecDeque<usize> = seeds.iter().copied().collect();
        let mut done = seeds.len();
        if done + decisions > budget {
            for b in work.drain(..) {
                st.queued[b] = false;
            }
            self.reset(st, cur);
            return Err(0);
        }
        while let Some(b) = work.pop_front() {
            st.queued[b] = false;
            // With the set word it may allocate.
            if done + self.cost(st, b) + w + decisions > budget {
                // This visit is not made.
                for b in work.drain(..) {
                    st.queued[b] = false;
                }
                self.reset(st, cur);
                return Err(done);
            }
            done += self.cost(st, b);
            self.transfer(b, st, &mut cur, None);
            let s = st.slot[b];
            let same = match s {
                NONE => cur.iter().all(|&x| x == 0),
                s => st.slab[s as usize * w..(s as usize + 1) * w] == cur[..],
            };
            if same {
                continue;
            }
            let s = if s == NONE {
                let s = (st.slab.len() / w) as u32;
                st.slab.extend_from_slice(&cur);
                st.slot[b] = s;
                st.slotted.push(b);
                done += w;
                s
            } else {
                s
            };
            st.slab[s as usize * w..(s as usize + 1) * w].copy_from_slice(&cur);
            for &p in &self.cfg.preds[b] {
                if !std::mem::replace(&mut st.queued[p], true) {
                    work.push_back(p);
                }
            }
        }
        if done + decisions > budget {
            self.reset(st, cur);
            return Err(done);
        }
        for &b in zero_blocks {
            self.transfer(b, st, &mut cur, Some(dead));
        }
        self.reset(st, cur);
        Ok(done + decisions)
    }

    /// The work a visit of block `b` counts: one, and each of its statements, though it steps
    /// only through those that name the chunk's candidates (the budget is the function's size).
    fn cost(&self, _st: &Scratch, b: usize) -> usize {
        1 + self.func.blocks[b].stmts.len()
    }

    /// Gives back the slots this chunk used, and the buffer `cur`.
    fn reset(&self, st: &mut Scratch, cur: Vec<u64>) {
        for &(b, _) in self.rel {
            st.rel_from[b as usize] = NONE;
            st.rel_to[b as usize] = NONE;
        }
        for &b in &st.slotted {
            st.slot[b] = NONE;
        }
        st.slotted.clear();
        st.slab.clear();
        st.cur = cur;
    }

    /// `cur` = the live set at the start of block `b`, from its successors' sets; with `dead`,
    /// records the zero stores of candidates not live right after them.
    fn transfer(
        &self,
        b: usize,
        st: &Scratch,
        cur: &mut [u64],
        mut dead: Option<&mut Vec<(usize, usize)>>,
    ) {
        let w = self.words;
        let block = &self.func.blocks[b];
        let succ = |n: usize| match st.slot[n] {
            NONE => &st.zeros[..],
            s => &st.slab[s as usize * w..(s as usize + 1) * w],
        };
        cur.fill(0);
        match &block.term {
            Terminator::Call {
                dest, next, unwind, ..
            } => {
                cur.copy_from_slice(succ(next.0 as usize));
                // The whole of a candidate assigned by the call: on its normal edge only.
                if let Some(d) = dest.as_ref().filter(|d| d.proj.is_empty()) {
                    self.clear(cur, d.local);
                }
                if let Some(u) = unwind {
                    union(cur, succ(u.0 as usize));
                }
                if let Some(d) = dest {
                    // A part of a candidate written, or anything written through a pointer.
                    if !d.proj.is_empty() {
                        self.set(cur, d.local);
                    }
                    self.set_pointees(cur, d.local);
                }
            }
            _ => {
                for &n in &self.cfg.succs[b] {
                    union(cur, succ(n));
                }
            }
        }
        term_operands(&block.term, &mut |op| self.read(cur, op));
        let steps = match st.rel_from[b] {
            NONE => &self.rel[..0],
            f => &self.rel[f as usize..st.rel_to[b] as usize],
        };
        for &(_, si) in steps.iter().rev() {
            let (si, s) = (si as usize, &block.stmts[si as usize]);
            if let Some(dead) = dead.as_deref_mut() {
                if let Some(l) = super::zero_store(self.func, s) {
                    let c = self.idx[l.0 as usize];
                    if c != NONE && cur[c as usize / 64] & (1 << (c % 64)) == 0 {
                        dead.push((b, si));
                    }
                }
            }
            self.step(cur, s);
        }
        // No bit of a candidate no path from its zero stores reaches.
        let keep = self.floors.partition_point(|&f| f <= self.cfg.rpo[b]);
        clear_from(cur, keep);
    }

    /// The live set before statement `s`, from the one after it.
    fn step(&self, cur: &mut [u64], s: &Stmt) {
        if let Stmt::Assign(dest, rv) = s {
            if dest.proj.is_empty() {
                self.clear(cur, dest.local);
            } else {
                // A write through a pointer to a candidate (a store of a part of the candidate
                // itself uses nothing).
                self.set_pointees(cur, dest.local);
            }
            if let Rvalue::AddrOf(p) = rv {
                self.set(cur, p.local);
            }
        }
        stmt_operands(s, &mut |op| self.read(cur, op));
    }

    fn read(&self, cur: &mut [u64], op: &Operand) {
        if let Operand::Copy(p) = op {
            self.set(cur, p.local);
            self.set_pointees(cur, p.local);
        }
    }

    fn set(&self, cur: &mut [u64], l: Local) {
        let c = self.idx[l.0 as usize];
        if c != NONE {
            cur[c as usize / 64] |= 1 << (c % 64);
        }
    }

    fn set_pointees(&self, cur: &mut [u64], q: Local) {
        for &c in &self.ptr_to[q.0 as usize] {
            cur[c as usize / 64] |= 1 << (c % 64);
        }
    }

    fn clear(&self, cur: &mut [u64], l: Local) {
        let c = self.idx[l.0 as usize];
        if c != NONE {
            cur[c as usize / 64] &= !(1 << (c % 64));
        }
    }
}

fn union(cur: &mut [u64], other: &[u64]) {
    cur.iter_mut().zip(other).for_each(|(c, o)| *c |= o);
}

/// Clears the bits from `from` on.
fn clear_from(cur: &mut [u64], from: usize) {
    let (word, bit) = (from / 64, from % 64);
    if word >= cur.len() {
        return;
    }
    cur[word] &= (1u64 << bit).wrapping_sub(1);
    cur[word + 1..].fill(0);
}

/// Calls `f` with each local statement `s` names: its destination's, its operands', an address
/// it takes.
pub(super) fn stmt_locals(s: &Stmt, f: &mut impl FnMut(Local)) {
    stmt_operands(s, &mut |o| {
        if let Operand::Copy(p) = o {
            f(p.local);
        }
    });
    if let Stmt::Assign(dest, rv) = s {
        f(dest.local);
        if let Rvalue::AddrOf(p) = rv {
            f(p.local);
        }
    }
}

/// Calls `f` with each local terminator `t` names: its operands', a call's destination's.
pub(super) fn term_locals(t: &Terminator, f: &mut impl FnMut(Local)) {
    term_operands(t, &mut |o| {
        if let Operand::Copy(p) = o {
            f(p.local);
        }
    });
    if let Terminator::Call { dest: Some(d), .. } = t {
        f(d.local);
    }
}

/// Every block in postorder of a depth-first walk from the entry (then from each block it does
/// not reach): a backward pass that visits them in this order sees most successors first.
pub(super) fn postorder(succs: &[Vec<usize>]) -> Vec<usize> {
    let nb = succs.len();
    let mut seen = vec![false; nb];
    let mut order = Vec::with_capacity(nb);
    let mut stack: Vec<(usize, usize)> = vec![];
    for root in 0..nb {
        if std::mem::replace(&mut seen[root], true) {
            continue;
        }
        stack.push((root, 0));
        while let Some((b, k)) = stack.last_mut() {
            let b = *b;
            match succs[b].get(*k) {
                Some(&n) => {
                    *k += 1;
                    if !std::mem::replace(&mut seen[n], true) {
                        stack.push((n, 0));
                    }
                }
                None => {
                    order.push(b);
                    stack.pop();
                }
            }
        }
    }
    order
}
