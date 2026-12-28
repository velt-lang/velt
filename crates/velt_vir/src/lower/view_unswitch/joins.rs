//! Where a loop's copy goes on in the original, it enters it by the loop's head, as every jump into a
//! loop does. Entered in the middle of an iteration, the original would have a second way in, and the
//! passes over loops (velt_opt's, LLVM's) leave a function alone, or that part of it, where one of its
//! loops has two.
//!
//! So the way on is a number: the copy sets `resume` to say at which block it left, and jumps to the head,
//! before which a block tests it:
//!
//! ```text
//! head': switch resume { 1 => { resume = 0; goto <block 1> }, …, _ => goto head }
//! ```
//!
//! A block of a loop inside goes by that loop's head in the same way, so each loop has one way in. An
//! iteration of the original, which only a view runs, pays one test for it; the copy, nothing.

use rustc_hash::FxHashSet;

use crate::lower::cfg::remap_term;
use crate::lower::{cint, FnLower};
use crate::vir::{self, BlockId, Local, Operand, Place, Rvalue, Terminator, Ty};

/// A loop's head and its blocks.
pub(super) type Natural = (BlockId, FxHashSet<BlockId>);

impl FnLower<'_, '_> {
    /// Ends each of `edges`, the copy's ways on in the original, with its target. `loops`: the loop, then
    /// those inside it; `handed`: the locals the copy hands over; `entry`: the block every way from outside
    /// comes through.
    pub(super) fn join_by_heads(
        &mut self,
        loops: &[Natural],
        edges: Vec<(BlockId, BlockId)>,
        handed: Vec<Local>,
        entry: BlockId,
    ) {
        let Some((head, all)) = loops.first() else {
            return;
        };
        let mut targets: Vec<BlockId> = vec![];
        let within = |to: BlockId| to != *head && all.contains(&to);
        for (_, to) in &edges {
            if within(*to) && !targets.contains(to) {
                targets.push(*to);
            }
        }
        let resume = Place::local(self.temp(Ty::U32));
        let set = |n: usize| {
            let n = Rvalue::Use(cint(n as i128, Ty::U32));
            vir::Stmt::Assign(resume.clone(), n)
        };
        // Per loop, the block before its head, where one of the targets is inside.
        let before: Vec<Option<BlockId>> = (loops.iter())
            .map(|(h, body)| {
                let inside = targets.iter().any(|t| t != h && body.contains(t));
                inside.then(|| self.new_block())
            })
            .collect();
        let head_of = |b: BlockId| {
            let at = loops.iter().position(|(h, _)| *h == b);
            at.and_then(|i| before[i]).unwrap_or(b)
        };
        for (i, (_, term)) in self.blocks.iter_mut().enumerate() {
            if self.live[i] {
                *term = term.take().map(|t| remap_term(t, head_of));
            }
        }
        for (edge, to) in edges {
            let loc = self.block_locs[edge.0 as usize].1;
            let mut on = head_of(to);
            if let Some(n) = targets.iter().position(|t| *t == to) {
                self.add_stmt(edge, set(n + 1), loc);
                on = head_of(*head);
            }
            self.blocks[edge.0 as usize].1 = Some(Terminator::Goto(on));
        }
        for (i, (h, body)) in loops.iter().enumerate() {
            let Some(at) = before[i] else {
                continue;
            };
            let loc = self.block_locs[h.0 as usize].1;
            let mut cases = vec![];
            for (n, t) in targets.iter().enumerate() {
                if t == h || !body.contains(t) {
                    continue;
                }
                // By the head of the largest loop within this one that it is in.
                let inner = (loops.iter().enumerate())
                    .filter(|(k, (o, b))| *k != i && body.contains(o) && b.contains(t))
                    .max_by_key(|(_, (_, b))| b.len());
                let to = match inner {
                    Some((k, (o, _))) if o != t => before[k].unwrap_or(*o),
                    _ => {
                        let reset = self.new_block();
                        self.live[reset.0 as usize] = true;
                        self.add_stmt(reset, set(0), loc);
                        self.block_locs[reset.0 as usize].1 = loc;
                        self.blocks[reset.0 as usize].1 = Some(Terminator::Goto(head_of(*t)));
                        reset
                    }
                };
                cases.push((n as i128 + 1, to));
            }
            self.live[at.0 as usize] = true;
            self.block_locs[at.0 as usize] = (vec![], loc);
            self.blocks[at.0 as usize].1 = Some(Terminator::Switch {
                value: Operand::Copy(resume.clone()),
                cases,
                default: *h,
            });
        }
        if targets.is_empty() {
            return;
        }
        // Before the loop: no block to go on at, and a value for each local the copy hands over, as a path
        // by the head to a block that reads one passes no assignment of it (the number tells).
        let body = self.new_block();
        self.live[body.0 as usize] = true;
        self.blocks.swap(entry.0 as usize, body.0 as usize);
        self.block_locs.swap(entry.0 as usize, body.0 as usize);
        self.loc = self.block_locs[body.0 as usize].1;
        self.switch_to(entry);
        for l in handed {
            let ty = self.locals[l.0 as usize].ty;
            self.zero_slot(&Place::local(l), ty);
        }
        let loc = self.loc;
        self.add_stmt(entry, set(0), loc);
        self.goto(body);
    }

    fn add_stmt(&mut self, b: BlockId, s: vir::Stmt, loc: Option<vir::SrcLoc>) {
        self.blocks[b.0 as usize].0.push(s);
        self.block_locs[b.0 as usize].0.push(loc);
    }
}
