//! The exits that leave scopes, shared by the places that take them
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
//! A `finally` block on the way is a link too (`finally_link`): the block with what follows it.
//! Written out for each call of the `try` that may throw, blocks nested `d` deep with `n` such
//! calls each came to `n` to the power of `d` copies (#6786). A block has one copy per kind of
//! exit now (an error, `return`, each `break` and `continue`), and one more where the function
//! owns something else than at an exit before.
//!
//! What an exit carries is stored before, at the place it starts: an error in the `catch`'s slot
//! or the result, a returned value in the result or a local of its own. The order of the drops
//! and blocks is the one of an exit written out (`emit_exit`).

use std::fmt::Write;
use std::rc::Rc;

use super::drops::Carried;
use super::state::DropEntry;
use super::{unit, FnLower, ScopeKind};
use crate::vir::{BlockId, Local, Operand, Place, Rvalue, Ty};

/// Where an exit goes once the scopes it leaves are dropped.
#[derive(Clone, Debug)]
pub(super) enum ExitTo {
    /// The block of a `catch`, a loop's end or its next round.
    Block(BlockId),
    /// Out of the function with an error, which the result holds already. The local holds where
    /// it was thrown, for an `Uncaught …` report, when a `finally` block runs before.
    Caller(Option<Local>),
    /// Out of the function with this value (unit: the result holds it already).
    Return(Operand),
    /// Out of an async function or generator that is cancelled where it waits.
    Cancelled,
    /// Out of a generator that is closed where it yielded.
    Closed,
}

impl FnLower<'_, '_> {
    /// Leaves the scopes from `depth` on with an error stored already, to `to`, through links
    /// other exits share (module docs). `false`: nothing was emitted, the exit is to be written
    /// out.
    pub(super) fn error_exit(&mut self, depth: usize, to: ExitTo, carried: &Carried) -> bool {
        if self.exit_runs_finally(depth) {
            return self.finally_exit(depth, to, Some(carried));
        }
        // On an exit edge being emitted some scopes are left already.
        let plain =
            self.finally_left.is_empty() && self.scopes.iter().all(|s| s.pad_keep == usize::MAX);
        if !plain || !self.may_share_exit() || !self.leaves_drops(depth) {
            return false;
        }
        self.carrying_exits += 1;
        self.leave(depth, self.scopes.len(), &to, None);
        true
    }

    /// [`Self::error_exit`] of any exit that runs a `finally` block; `carried` as in `emit_exit`.
    pub(super) fn finally_exit(
        &mut self,
        depth: usize,
        to: ExitTo,
        carried: Option<&Carried>,
    ) -> bool {
        // Lowering such a write or call changes how the code in it is lowered, the block too.
        let special = self.refusing || self.slot_catch || self.any_write;
        if special || !self.may_share_exit() || !self.exit_runs_finally(depth) {
            return false;
        }
        self.carrying_exits += u32::from(carried.is_some());
        let to = match to {
            ExitTo::Caller(_) => ExitTo::Caller(self.keep_throw_loc()),
            to => to,
        };
        self.leave(depth, self.scopes.len(), &to, carried);
        true
    }

    /// Is this a place whose exits depend on nothing but what the scopes own? Not in a pad, in a
    /// drop a scope doesn't show (`Pads::popped`), nor in the conversion of a value a failure
    /// drops.
    fn may_share_exit(&self) -> bool {
        !self.dead() && !self.pads_busy() && self.cast_fail.idle()
    }

    /// Does an exit that leaves the scopes from `depth` on drop anything?
    fn leaves_drops(&self, depth: usize) -> bool {
        let mut drops = self.scopes.iter().skip(depth).flat_map(|s| &s.drops);
        drops.any(|d| self.drops_something(d))
    }

    /// Ends the block being filled with a jump to the links that leave the scopes `depth..below`
    /// for `to` (the ones from `below` on are left already).
    fn leave(&mut self, depth: usize, below: usize, to: &ExitTo, carried: Option<&Carried>) {
        // The innermost `finally` on the way: what is after it is behind its link.
        let fin = (depth..below).rev().find(|&i| {
            matches!(self.scopes[i].kind, ScopeKind::Finally(Some(_))) && !self.left_by_edge(i)
        });
        let from = fin.map_or(depth, |f| f + 1);
        let entries = self.owned_entries(from, below);
        self.jump_to_links(from, &entries, |lw| match fin {
            Some(f) => lw.finally_link(depth, f, to, carried),
            None => lw.end_link(to),
        });
    }

    /// Ends the block being filled, leaving the whole function, which is cancelled where it
    /// waits: what every scope owns is dropped, without `finally` blocks (`emit_cancel_drops`).
    /// Each `await` wrote out the drops of all values alive there, so a function that makes a
    /// value before each of its `n` awaits had `n * n / 2` of them.
    pub(super) fn cancel_exit(&mut self) {
        if !self.may_share_exit() {
            self.emit_cancel_drops();
            return self.finish_cancel();
        }
        let entries = self.kept_entries(0..self.scopes.len());
        self.jump_to_links(0, &entries, |lw| lw.end_link(&ExitTo::Cancelled));
    }

    /// Leaves a generator closed where it yielded, as `return;` there would. `false`: nothing was
    /// emitted.
    pub(super) fn close_exit(&mut self) -> bool {
        let shared = self.may_share_exit();
        if shared {
            self.leave(0, self.scopes.len(), &ExitTo::Closed, None);
        }
        shared
    }

    /// Ends the block being filled with a jump to the links that drop `entries` (of the scopes
    /// from `from` on, outermost first), the last going on to the block `end` gives.
    fn jump_to_links(
        &mut self,
        from: usize,
        entries: &[(usize, usize, DropEntry)],
        end: impl FnOnce(&mut Self) -> BlockId,
    ) {
        let (cur, loc) = (self.cur, self.loc);
        let known = std::mem::take(&mut self.str_datas);
        let kept: Vec<usize> = self.scopes.iter().map(|s| s.pad_keep).collect();
        let mut next = end(self);
        // A link is what it drops and the link it goes on to, which says all that is outside it.
        let mut outside = format!("{next:?}:{}", self.exit_mode());
        if self.cx.unwind_pads() {
            // A drop that panics unwinds through what the scopes outside own too.
            let _ = write!(outside, "{}|", self.owned_key(0, from));
        }
        for (i, j, d) in entries {
            let key = format!("{outside};{}", self.link_key(d));
            let known = self.pads.exits.get(&key).copied();
            next = known.unwrap_or_else(|| self.drop_link((*i, *j, d), &kept, next));
            outside = format!("{next:?}");
            self.pads.exits.insert(key, next);
        }
        for (s, k) in self.scopes.iter_mut().zip(kept) {
            s.pad_keep = k;
        }
        self.str_datas = known;
        self.switch_to(cur);
        self.loc = loc;
        self.goto(next);
    }

    /// The link that drops `d`, entry `j` of scope `i`, and goes on to `next`; `kept` is what a
    /// pad keeps of each scope at the place the exit starts.
    fn drop_link(
        &mut self,
        (i, j, d): (usize, usize, &DropEntry),
        kept: &[usize],
        next: BlockId,
    ) -> BlockId {
        let start = self.exit_block();
        // A pad of a call in this drop drops the entries before it.
        for (k, s) in self.scopes.iter_mut().enumerate() {
            s.pad_keep = match k.cmp(&i) {
                std::cmp::Ordering::Less => kept[k],
                std::cmp::Ordering::Equal => j,
                std::cmp::Ordering::Greater => 0,
            };
        }
        self.drop_entry(d);
        self.goto(next);
        self.keep_pattern(d);
        start
    }

    /// The link that leaves the scopes `depth..=f` for `to`, running the `finally` block of scope
    /// `f` after what that scope owns: the block is lowered here, and what is outside it left as
    /// from any other place.
    fn finally_link(
        &mut self,
        depth: usize,
        f: usize,
        to: &ExitTo,
        carried: Option<&Carried>,
    ) -> BlockId {
        let ScopeKind::Finally(Some(block)) = &self.scopes[f].kind else {
            super::ice("a `finally` link without its block");
        };
        let block = block.clone();
        // The block is one lowering of its `try` (each makes its own), so it names the scopes
        // around it and the locals it may read; what those own and hold is in the key. An exit
        // from another `finally` block has left some of the scopes.
        let place = carried.map(|c| format!("{:?}:{}:{}", c.place, c.ty.0, c.tag.is_some()));
        let left: Vec<usize> = (0..f).filter(|&i| self.left_by_edge(i)).collect();
        let key = format!(
            "F{:p}:{to:?}:{place:?}:{}:{left:?}:{}",
            Rc::as_ptr(&block),
            self.exit_mode(),
            self.owned_key(0, f + 1)
        );
        if let Some(&b) = self.pads.exits.get(&key) {
            return b;
        }
        for (_, _, d) in self.owned_entries(0, f + 1) {
            self.keep_pattern(&d);
        }
        let start = self.exit_block();
        let kept: Vec<usize> = self.scopes.iter().map(|s| s.pad_keep).collect();
        for s in self.scopes.iter_mut().skip(f + 1) {
            s.pad_keep = 0;
        }
        self.leave_scope(f, carried);
        if !self.dead() {
            self.leave(depth, f, to, carried);
        }
        for (s, k) in self.scopes.iter_mut().zip(kept) {
            s.pad_keep = k;
        }
        self.pads.exits.insert(key, start);
        self.pads.keyed_blocks.push(block);
        start
    }

    /// What else the code of an exit depends on, for a key: a generator being closed ends in
    /// another way (`async_fn::AsyncCx::closing`), and a cancelled function runs other code.
    fn exit_mode(&self) -> String {
        let closing = self.asyncx.as_ref().is_some_and(|a| a.closing());
        format!("{:?}:{}:{closing}", self.mode, self.cancelling)
    }

    /// The block that ends an exit: it goes where `to` says.
    fn end_link(&mut self, to: &ExitTo) -> BlockId {
        if let ExitTo::Block(b) = to {
            return *b;
        }
        let key = format!("{to:?}:{}", self.exit_mode());
        if let Some(&b) = self.pads.exits.get(&key) {
            return b;
        }
        let b = self.exit_block();
        match to {
            ExitTo::Block(_) => {}
            ExitTo::Caller(thrown) => {
                self.restore_throw_loc(*thrown);
                self.error_return();
            }
            ExitTo::Return(v) => self.exit_return(v.clone()),
            ExitTo::Cancelled => self.finish_cancel(),
            ExitTo::Closed => self.finish_close(),
        }
        self.pads.exits.insert(key, b);
        b
    }

    /// The function's return with an error, which the result holds already.
    pub(super) fn error_return(&mut self) {
        if self.asyncx.is_some() && !self.dead() {
            self.finish_poll_err();
        } else {
            self.exit_return(unit());
        }
    }

    /// What an exit drops of the scopes `from..to`: scope, index in it, entry.
    fn owned_entries(&self, from: usize, to: usize) -> Vec<(usize, usize, DropEntry)> {
        self.kept_entries((from..to).filter(|&i| !self.left_by_edge(i)))
    }

    /// What `scopes` own that no exit has dropped yet, as [`Self::owned_entries`].
    fn kept_entries(&self, scopes: impl Iterator<Item = usize>) -> Vec<(usize, usize, DropEntry)> {
        let of = |i: usize| {
            let s = &self.scopes[i];
            let kept = s.drops.iter().take(s.pad_keep).enumerate();
            kept.map(move |(j, d)| (i, j, d.clone()))
        };
        (scopes.flat_map(of))
            .filter(|(_, _, d)| self.drops_something(d))
            .collect()
    }

    /// What the scopes `from..to` own now, for a key.
    fn owned_key(&self, from: usize, to: usize) -> String {
        let mut key = String::new();
        for s in &self.scopes[from..to] {
            for d in s.drops.iter().take(s.pad_keep) {
                key.push_str(&self.link_key(d));
            }
            key.push('/');
        }
        key
    }

    /// What the link dropping `d` depends on.
    fn link_key(&self, d: &DropEntry) -> String {
        let mut key = String::new();
        self.entry_key(d, &mut key);
        if let DropEntry::Temp(p, _) = d {
            // A function value's temporary may be held by its environment alone (callee.rs).
            if let Some(env) = self.held_fns.get(&p.local) {
                let _ = write!(key, "={}", env.0);
            }
        }
        key.push(';');
        key
    }

    /// Keeps the pattern a key names by its address (`Pads::keyed_pats`).
    fn keep_pattern(&mut self, d: &DropEntry) {
        if let DropEntry::Rest(_, _, pat) = d {
            self.pads.keyed_pats.push(pat.clone());
        }
    }

    /// The local that holds `v`, of type `ty`, while the `finally` blocks of an exit run: one for
    /// each kind of value and each exit such a block may start on its way, so that the exits of
    /// one kind find it in the same place.
    pub(super) fn exit_value(&mut self, v: Operand, ty: Ty) -> Place {
        let level = self.finally_left.len();
        let known = (self.pads.exit_values.iter()).find(|(l, t, _)| (*l, *t) == (level, ty));
        let l = match known {
            Some((_, _, l)) => *l,
            None => {
                let l = self.temp(ty);
                self.pads.exit_values.push((level, ty, l));
                l
            }
        };
        self.assign(Place::local(l), Rvalue::Use(v));
        Place::local(l)
    }

    /// Where the error being thrown came from, held while `finally` blocks run
    /// ([`Self::save_throw_loc`]).
    fn keep_throw_loc(&mut self) -> Option<Local> {
        let at = self.save_throw_loc(0)?;
        let held = self.exit_value(Operand::Copy(Place::local(at)), Ty::Ptr);
        Some(held.local)
    }

    /// A new block of an exit, being filled.
    fn exit_block(&mut self) -> BlockId {
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        self.switch_to(b);
        b
    }
}
