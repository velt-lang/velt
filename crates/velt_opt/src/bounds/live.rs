//! Which locals are live at each block's entry, so that `bounds` forgets what it knows of the dead
//! ones: a copy of a length checked once (`_66 = xs.1`) keeps its facts through every join of the
//! loops around it until it is assigned again, and a counter its loop is done with keeps its own,
//! filling a state's room for facts (`domain::MAX_FACTS`) with ones nothing reads. Forgetting is
//! always sound; it only gives up what no later check can use.
//!
//! Only the tracked locals (`Cx::tracks`) are followed, numbered densely: nothing in a state
//! names another local, and in a large function they are a few of its locals.

use velt_vir::vir::{Function, Operand, Place, Stmt, Terminator};

use super::domain::{kill, State};
use super::transfer::Cx;
use crate::visit::successors;

/// Per block, a bit per tracked local: live at its entry (read on some path before it is
/// assigned).
pub(super) struct Live {
    /// Per local: its bit's index, `u32::MAX` for one not tracked.
    index: Vec<u32>,
    pub(super) blocks: Vec<Vec<u64>>,
}

impl Live {
    /// Whether local `l` is live in `bits` (one block's); an untracked local counts as live.
    fn has(&self, bits: &[u64], l: u32) -> bool {
        match self.index.get(l as usize) {
            Some(&i) if i != u32::MAX => bits[i as usize / 64] & (1 << (i % 64)) != 0,
            _ => true,
        }
    }

    /// The most tracked locals live at a block's entry: what a state holds values and facts of
    /// at most, the rest pruned (`prune`).
    pub(super) fn most(&self) -> usize {
        (self.blocks.iter())
            .map(|b| b.iter().map(|w| w.count_ones() as usize).sum::<usize>())
            .max()
            .unwrap_or(0)
    }
}

/// Liveness of the `tracked` locals of `func`, whose blocks' ranks in a reverse postorder are
/// `rpo` (`usize::MAX` for an unreachable one, never analysed).
pub(super) fn live_in(func: &Function, tracked: &[bool], rpo: &[usize]) -> Live {
    let n = func.blocks.len();
    let mut index = vec![u32::MAX; func.locals.len()];
    let mut count = 0u32;
    for (l, _) in tracked.iter().enumerate().filter(|(_, t)| **t) {
        if let Some(i) = index.get_mut(l) {
            *i = count;
            count += 1;
        }
    }
    let words = (count as usize).div_ceil(64);
    // Per block: the locals it reads before assigning (`uses`), and those it assigns whole.
    let mut uses = vec![vec![0u64; words]; n];
    let mut defs = vec![vec![0u64; words]; n];
    let bit = |l: u32| match index.get(l as usize) {
        Some(&i) if i != u32::MAX => Some(i),
        _ => None,
    };
    let set = |bits: &mut Vec<u64>, i: u32| bits[i as usize / 64] |= 1 << (i % 64);
    let has = |bits: &[u64], i: u32| bits[i as usize / 64] & (1 << (i % 64)) != 0;
    for (b, block) in func.blocks.iter().enumerate() {
        let (u, d) = (&mut uses[b], &mut defs[b]);
        let read = |u: &mut Vec<u64>, d: &Vec<u64>, pl: &Place| {
            if let Some(i) = bit(pl.local.0) {
                if !has(d, i) {
                    set(u, i);
                }
            }
        };
        for s in &block.stmts {
            crate::visit::stmt_operands(s, &mut |op| {
                if let Operand::Copy(pl) = op {
                    read(u, d, pl);
                }
            });
            if let Stmt::Assign(pl, rv) = s {
                if let velt_vir::vir::Rvalue::AddrOf(p) = rv {
                    read(u, d, p);
                }
                if pl.proj.is_empty() {
                    if let Some(i) = bit(pl.local.0) {
                        set(d, i);
                    }
                } else {
                    // A part written, through the local or in it: the rest stays.
                    read(u, d, pl);
                }
            }
        }
        crate::visit::term_operands(&block.term, &mut |op| {
            if let Operand::Copy(pl) = op {
                read(u, d, pl);
            }
        });
        if let Terminator::Call { dest: Some(pl), .. } = &block.term {
            if !pl.proj.is_empty() {
                read(u, d, pl);
            }
        }
    }
    let mut live = uses.clone();
    if words > 0 {
        let succ: Vec<Vec<usize>> = (func.blocks.iter())
            .map(|b| {
                successors(&b.term)
                    .into_iter()
                    .map(|s| s.0 as usize)
                    .filter(|s| *s < n)
                    .collect()
            })
            .collect();
        // The reachable blocks in postorder: a block after its successors but along back edges,
        // so that each round carries liveness around a loop once.
        let mut post: Vec<usize> = (0..n).filter(|b| rpo[*b] != usize::MAX).collect();
        post.sort_unstable_by_key(|b| std::cmp::Reverse(rpo[*b]));
        // Backwards to a fixpoint: live in = uses | (live out & !defs).
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &post {
                for w in 0..words {
                    let out = succ[b].iter().fold(0u64, |acc, s| acc | live[*s][w]);
                    let new = uses[b][w] | (out & !defs[b][w]);
                    if new != live[b][w] {
                        live[b][w] = new;
                        changed = true;
                    }
                }
            }
        }
    }
    Live {
        index,
        blocks: live,
    }
}

/// Forgets in `st` (a state on the way into block `b`) what names a local dead there, or the
/// `u64` view of a dead signed local (`Cx::signed_term`, `Cx::pos_term`).
pub(super) fn prune(cx: &Cx, st: &mut State, live: &Live, b: usize) {
    let bits = &live.blocks[b];
    let locals = cx.func.locals.len() as u32;
    let signed_base = cx.signed_term(0);
    let dead = |t: u32| -> bool {
        let l = if t < locals {
            t
        } else if t >= signed_base && t < signed_base + 2 * locals {
            (t - signed_base) % locals
        } else {
            return false;
        };
        !live.has(bits, l)
    };
    let mut named: Vec<u32> = vec![];
    named.extend(
        st.vals
            .iter()
            .flat_map(|(l, v)| [Some(*l), v.base])
            .flatten(),
    );
    named.extend(st.facts.iter().flat_map(|f| [f.x, Some(f.y)]).flatten());
    named.extend(st.conds.iter().map(|c| c.c));
    named.extend(st.casts.iter().flat_map(|(s, u)| [*s, *u]));
    named.extend(st.eqs.iter().flat_map(|(l, t, _)| [*l, *t]));
    named.extend(st.signed.ivs.keys().copied());
    named.extend(st.signed.conds.iter().map(|c| c.c));
    named.retain(|t| dead(*t));
    named.sort_unstable();
    named.dedup();
    // As if each were assigned: what is known of a dead term moves to a live one that is it plus
    // a constant (`domain::kill`'s rebase), a copy made before the term was checked.
    for t in named {
        kill(st, t);
    }
}
