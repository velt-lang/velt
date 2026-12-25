//! The exits an error takes out of the scopes it leaves, shared by the places that throw
//! (docs/internals/design/unwinding.md has the same for panics: cleanup.rs).
//!
//! Every call that may throw needs a way out that drops what the function owns at that point.
//! Written out at each place, a literal of `n` fields whose reads may throw (`{ a: b.a ?? c.a,
//! … }` of a type a `Proxy` may stand for) drops the values before it `n` times over: the code
//! grows with the square of `n`. So a way out is a chain of links, one per drop entry, from the
//! innermost to the outermost, each going on to the link of the entry before it, and the last to
//! the `catch` or the return. Links are cached by the entries and the states they read, so the
//! next field adds one link.
//!
//! Only the drops are shared: the error is stored before (in the `catch`'s slot or the result),
//! at the place that threw. The order of the drops is the one of an exit written out
//! (`emit_exit`). An exit that runs a `finally` block, or that starts in one, is written out:
//! the block is code of the program, which may leave another way.

use super::state::DropEntry;
use super::{unit, FnLower};
use crate::vir::BlockId;

/// Where an error goes once the scopes it leaves are dropped.
#[derive(Clone, Copy, Debug)]
pub(super) enum ErrorTo {
    /// The block of a `catch`.
    Handler(BlockId),
    /// Out of the function: the result holds it already.
    Caller,
}

impl FnLower<'_, '_> {
    /// Leaves the scopes from `depth` on with an error stored already, to `to`, through links
    /// other exits share (module docs).
    pub(super) fn error_exit(&mut self, depth: usize, to: ErrorTo) -> bool {
        // On an exit edge being emitted some scopes are left already.
        let plain = self.finally_left.is_empty()
            && !self.pads_inside()
            && self.scopes.iter().all(|s| s.pad_keep == usize::MAX)
            && !self.exit_runs_finally(depth);
        if self.dead() || !plain {
            return false;
        }
        let entries: Vec<(usize, usize, DropEntry)> = (self.scopes.iter().enumerate())
            .skip(depth)
            .flat_map(|(i, s)| (s.drops.iter().enumerate()).map(move |(j, d)| (i, j, d.clone())))
            .filter(|(_, _, d)| self.drops_something(d))
            .collect();
        if entries.is_empty() {
            return false;
        }
        self.carrying_exits += 1;
        let (cur, loc) = (self.cur, self.loc);
        let known = std::mem::take(&mut self.str_datas);
        let mut key = format!("{to:?}:{:?}:{}:", self.mode, self.cancelling);
        if self.cx.unwind_pads() {
            // A drop that panics unwinds through what the scopes outside own too.
            for d in self.scopes[..depth].iter().flat_map(|s| &s.drops) {
                key.push_str(&self.entry_key(d));
                key.push(';');
            }
            key.push('|');
        }
        let mut next = match self.pads.exits.get(&key) {
            Some(&b) => b,
            None => {
                let b = self.exit_block();
                match to {
                    ErrorTo::Handler(h) => self.goto(h),
                    ErrorTo::Caller if self.asyncx.is_some() => self.finish_poll_err(),
                    ErrorTo::Caller => self.exit_return(unit()),
                }
                self.pads.exits.insert(key.clone(), b);
                b
            }
        };
        for (i, j, d) in &entries {
            key.push_str(&self.entry_key(d));
            if let DropEntry::Temp(p, _) = d {
                // A function value's temporary may be held by its environment alone (callee.rs).
                if let Some(env) = self.held_fns.get(&p.local) {
                    key.push_str(&format!("={}", env.0));
                }
            }
            key.push(';');
            if let Some(&b) = self.pads.exits.get(&key) {
                next = b;
                continue;
            }
            let start = self.exit_block();
            // A pad of a call in this drop drops the entries before it.
            for (k, s) in self.scopes.iter_mut().enumerate().skip(*i) {
                s.pad_keep = if k == *i { *j } else { 0 };
            }
            self.drop_entry(d);
            for s in self.scopes.iter_mut().skip(*i) {
                s.pad_keep = usize::MAX;
            }
            self.goto(next);
            if let DropEntry::Rest(_, _, pat) = d {
                self.pads.keyed_pats.push(pat.clone());
            }
            self.pads.exits.insert(key.clone(), start);
            next = start;
        }
        self.str_datas = known;
        self.switch_to(cur);
        self.loc = loc;
        self.goto(next);
        true
    }

    /// A new block of an exit, being filled.
    fn exit_block(&mut self) -> BlockId {
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        self.switch_to(b);
        b
    }
}
