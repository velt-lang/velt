//! The shared tails of error exits (docs/internals/design/unwinding.md "Error exits"). An error
//! leaving for a `catch` or out of the function drops what the scopes it leaves own, innermost
//! first. Written out at every place that may throw, a literal or spread whose n parts each may
//! throw had n * n / 2 drops: the k-th part's exit drops the k - 1 parts before it (#6744).
//!
//! Instead an error's exit is a chain of links, one per drop entry, as a cleanup pad is
//! (cleanup.rs): each drops its entry and jumps to the link of the entry outside it, the
//! outermost to the end (the handler, or the return). Links are cached by what they drop and the
//! states they read, so the exits in one ownership state share them and a new part adds one.
//!
//! An exit that runs code of the program (a `finally` block, what `DropEntry::Run` holds, a
//! generator's close) is written out as before: that code may throw or await itself.

use rustc_hash::FxHashMap;
use std::fmt::Write;

use super::state::DropEntry;
use super::{unit, FnLower};
use crate::vir::BlockId;

/// Where an error's exit ends.
#[derive(Clone, Copy, Debug)]
pub(super) enum ExitEnd {
    /// The handler of a `catch`, which finds the error in its slot.
    Handler(BlockId),
    /// The function's return, the error written through its out-pointer.
    Return,
}

/// The error exits of the function being lowered.
#[derive(Default)]
pub(super) struct ExitTails {
    /// The first block of the tail for each chain of entries (by key, outermost first).
    cache: FxHashMap<String, BlockId>,
    /// The patterns the keys name by address, kept alive (cleanup.rs `Pads::keyed_pats`).
    keyed_pats: Vec<std::rc::Rc<velt_sema::hir::Pat>>,
}

impl FnLower<'_, '_> {
    /// Leaves the scopes from `depth` on for `end`, the error stored where `end` wants it, by
    /// the shared tail for what they own. `false`, with nothing emitted, where the exit has to
    /// be written out (module docs).
    pub(super) fn exit_by_tail(&mut self, depth: usize, end: ExitEnd) -> bool {
        if self.dead() || self.pads.busy() || self.exit_runs_finally(depth) {
            return false;
        }
        // What the exit drops, outermost first, and where: scope, index in it.
        let mut left: Vec<(usize, usize, DropEntry)> = vec![];
        for i in (depth..self.scopes.len()).filter(|&i| !self.left_by_edge(i)) {
            let s = &self.scopes[i];
            let kept = s.drops.iter().take(s.pad_keep).enumerate();
            left.extend(kept.map(|(j, d)| (i, j, d.clone())));
        }
        if left.is_empty() || left.iter().any(|(_, _, d)| self.runs_program_code(d)) {
            return false;
        }
        // The pads of the calls in a link drop what the frame owns outside it.
        let mut key = format!("{end:?}:{:?};", self.mode);
        if self.cx.unwind_pads() {
            for s in &self.scopes[..depth] {
                for d in s.drops.iter().take(s.pad_keep) {
                    key.push_str(&self.link_key(d));
                }
                key.push('|');
            }
        }
        let (cur, loc) = (self.cur, self.loc);
        let known = std::mem::take(&mut self.str_datas);
        let kept = self.pad_kept(depth);
        let mut next = match end {
            ExitEnd::Handler(b) => b,
            ExitEnd::Return => self.error_return_block(),
        };
        for (n, (i, j, d)) in left.iter().enumerate() {
            key.push_str(&self.link_key(d));
            if let Some(&b) = self.exit_tails.cache.get(&key) {
                next = b;
                continue;
            }
            let start = self.new_block();
            self.live[start.0 as usize] = true;
            self.switch_to(start);
            // While the entry is dropped the frame owns the ones before it.
            for s in depth..self.scopes.len() {
                self.scopes[s].pad_keep = match s.cmp(i) {
                    std::cmp::Ordering::Less => kept[s - depth],
                    std::cmp::Ordering::Equal => *j,
                    std::cmp::Ordering::Greater => 0,
                };
            }
            self.drop_entry(&left[n].2);
            self.goto(next);
            if let DropEntry::Rest(_, _, pat) = d {
                self.exit_tails.keyed_pats.push(pat.clone());
            }
            self.exit_tails.cache.insert(key.clone(), start);
            next = start;
        }
        self.restore_pad_kept(depth, kept);
        self.str_datas = known;
        self.switch_to(cur);
        self.loc = loc;
        self.goto(next);
        true
    }

    /// The block that ends an error's way out of the function.
    fn error_return_block(&mut self) -> BlockId {
        if let Some(&b) = self.exit_tails.cache.get("") {
            return b;
        }
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        self.switch_to(b);
        self.error_return();
        self.exit_tails.cache.insert(String::new(), b);
        b
    }

    /// Returns with the error written and everything dropped.
    pub(super) fn error_return(&mut self) {
        if self.asyncx.is_some() && !self.dead() {
            self.finish_poll_err();
        } else {
            self.exit_return(unit());
        }
    }

    /// May dropping `d` run code lowered here that throws or awaits?
    fn runs_program_code(&self, d: &DropEntry) -> bool {
        match d {
            DropEntry::Run(..) => true,
            DropEntry::Local(id) => {
                let i = &self.info[id.0 as usize];
                i.gen.is_some() || i.gen_object.is_some()
            }
            _ => false,
        }
    }

    /// What the link dropping `d` depends on.
    fn link_key(&self, d: &DropEntry) -> String {
        let mut key = self.entry_key(d);
        let held = match d {
            DropEntry::Local(id) => self.info[id.0 as usize].vir.map(|l| l.0),
            DropEntry::Temp(p, _) => self.held_fns.get(&p.local).map(|l| l.0),
            _ => None,
        };
        if let Some(l) = held {
            let _ = write!(key, "@{l}");
        }
        key.push(';');
        key
    }
}
