//! Cleanup pads (docs/internals/design/unwinding.md "Cleanup in unwound frames", vir.rs
//! invariant 14): in a program that catches Velt panics, a call that may unwind in a frame that
//! owns values gets an unwind edge to a pad that drops what the open scopes own (their cancel
//! drops: no `finally`, no `catch`) and then continues the unwind (`velt_eh_resume`).
//!
//! A pad is a chain of links, one per drop entry, from the innermost to the outermost, each
//! jumping to the pad of the entries outside it; the empty pad calls `velt_eh_resume`. Links are
//! cached by the entries and the states they read, so calls in one ownership state share a pad
//! and a new temporary adds one link.

use std::fmt::Write as _;

use rustc_hash::FxHashMap;
use velt_sema::hir::{LocalId, TyId};

use super::state::{DropEntry, LState};
use super::FnLower;

/// What an `await` drops when it is cancelled (its pending child: the awaited future, a join's
/// children and their results), for the pads of the calls that poll it (`awaiting`).
pub(super) type Awaited = std::rc::Rc<dyn for<'a, 'b, 'c> Fn(&'c mut FnLower<'a, 'b>)>;
use crate::eh;
use crate::vir::{self, BlockId};

/// The cleanup pads of the function being lowered.
#[derive(Default)]
pub(super) struct Pads {
    /// The first block of the pad for each chain of entries (by key, outermost first).
    cache: FxHashMap<String, BlockId>,
    /// The links of the exits errors take (error_exits.rs), by key as in `cache`.
    pub(super) exits: FxHashMap<String, BlockId>,
    /// The `finally` blocks those keys name by address, kept alive as `keyed_pats` are.
    pub(super) keyed_blocks: Vec<std::rc::Rc<velt_sema::hir::Block>>,
    /// The locals that hold what an exit carries through `finally` blocks (error_exits.rs
    /// `exit_value`), by how many such blocks it starts in and its type.
    pub(super) exit_values: Vec<(usize, vir::Ty, vir::Local)>,
    /// The patterns of the `Rest` entries the keys in `cache` name by address (`entry_key`),
    /// kept alive while the function is lowered: a pattern made later (a `switch` makes one per
    /// case and drops it after the case) can't be allocated at one of their addresses and take
    /// a pad that drops what another pattern leaves. Without them, which pads were shared
    /// depended on the allocator, and the VIR on the threads of the check.
    pub(super) keyed_pats: Vec<std::rc::Rc<velt_sema::hir::Pat>>,
    /// The block calling `velt_eh_resume`, once built.
    resume: Option<BlockId>,
    /// In a poll or resume function: the block marking the state machine finished before the
    /// resume, once built, and the one of the release of its context frame (`context_release`),
    /// which doesn't release the frame again.
    machine_resume: [Option<BlockId>; 2],
    /// While a pad is lowered: its calls get no unwind edge.
    inside: bool,
    /// What the frame owns outside the scopes while a drop is emitted, innermost: the entries
    /// of the scope `pop_scope` is dropping that are not dropped yet (it pops the scope first),
    /// and the new value of a local whose old value `drop_old` is dropping.
    pub(super) popped: Vec<DropEntry>,
    /// While the poll of an awaited child is emitted: what drops that child (`awaiting`).
    awaited: Option<Awaited>,
    /// The locals whose old value `drop_old` is dropping: a pad doesn't drop them again.
    pub(super) dropping: Vec<LocalId>,
}

/// What a frame owns outside its scopes ([`Pads::take_outside`]).
pub(super) struct Outside {
    popped: Vec<DropEntry>,
    awaited: Option<Awaited>,
}

impl Pads {
    /// Takes what the frame owns outside the scopes, for code that runs after all of it is dropped.
    pub(super) fn take_outside(&mut self) -> Outside {
        Outside {
            popped: std::mem::take(&mut self.popped),
            awaited: self.awaited.take(),
        }
    }

    pub(super) fn put_outside(&mut self, outside: Outside) {
        self.popped = outside.popped;
        self.awaited = outside.awaited;
    }
}

/// What the program's lowering knows of cleanup pads (`Cx::unwinding`).
#[derive(Default)]
pub(super) struct Unwinding {
    /// Whether calls get cleanup pads, once asked.
    on: Option<bool>,
    /// They do whether or not the program catches (`LowerOptions::pads`).
    pub(super) always: bool,
}

impl super::Cx<'_> {
    /// Whether this program's calls get cleanup pads: it catches (sema demanded `panic_raise`, so
    /// `catchUnwind` is live) or every program's do (`LowerOptions::pads`), and the target unwinds.
    /// `VELT_UNWIND_PADS`, for measuring only: `0` turns them off, `1` on where the target unwinds.
    pub(super) fn unwind_pads(&mut self) -> bool {
        crate::lower::record::answer("unwind_pads", (), |_| self.find_unwind_pads())
    }

    fn find_unwind_pads(&mut self) -> bool {
        if let Some(on) = self.unwinding.on {
            return on;
        }
        let index = velt_common::std_hooks::hook_index::panic_raise;
        let on = eh::Catching::of_triple(&self.target).catches()
            && match std::env::var("VELT_UNWIND_PADS").as_deref() {
                Ok("0") => false,
                Ok("1") => true,
                _ => self.unwinding.always || self.demands(index),
            };
        self.unwinding.on = Some(on);
        on
    }
}

impl FnLower<'_, '_> {
    /// The unwind edge of a call of `callee` emitted now: the pad dropping what the frame owns,
    /// or `None` (the program doesn't catch, the callee can't unwind, the frame owns nothing,
    /// or this is a pad's own call). Every call in a state machine's body (an async function's
    /// poll, a generator's resume) that may unwind gets one: its pads drop what the state holds
    /// as what any frame owns, and end by marking the state finished (`machine_resume_block`).
    pub(super) fn cleanup_pad(&mut self, callee: &vir::Callee) -> Option<BlockId> {
        if self.pads.inside || self.dead() || !eh::may_unwind(callee) || !self.cx.unwind_pads() {
            return None;
        }
        // What the frame owns now: what an exit edge being emitted has dropped is not
        // (`Scope::pad_keep`), what `pop_scope` has not dropped yet still is (`popped`).
        let entries: Vec<DropEntry> = (self.scopes.iter())
            .flat_map(|s| s.drops.iter().take(s.pad_keep))
            .chain(&self.pads.popped)
            .filter(|d| self.drops_something(d))
            .cloned()
            .collect();
        // A state machine's pads end by marking it finished, also where the frame owns nothing.
        let machine = self.asyncx.is_some();
        if entries.is_empty() && !machine {
            return None;
        }
        let (cur, loc) = (self.cur, self.loc);
        let known = std::mem::take(&mut self.str_datas);
        self.pads.inside = true;
        let mut next = match machine {
            true => self.machine_resume_block(),
            false => self.resume_block(),
        };
        let mut key = String::new();
        for d in &entries {
            next = match d {
                DropEntry::Disposing(p, ty, from) => {
                    self.object_links(&mut key, (p, *ty, *from), next)
                }
                _ => self.link(&mut key, d, next),
            };
        }
        if let Some(drop_child) = self.pads.awaited.clone() {
            // The awaited child first, as the `await`'s cancel block drops it before the scopes'.
            let start = self.new_block();
            self.live[start.0 as usize] = true;
            self.switch_to(start);
            drop_child(self);
            self.goto(next);
            next = start;
        }
        self.pads.inside = false;
        self.str_datas = known;
        self.switch_to(cur);
        self.loc = loc;
        Some(next)
    }

    /// The link of `d` before the pad `next`, whose key `key` is: made once per key.
    fn link(&mut self, key: &mut String, d: &DropEntry, next: BlockId) -> BlockId {
        self.entry_key(d, key);
        key.push(';');
        if let Some(&b) = self.pads.cache.get(key) {
            return b;
        }
        let start = self.new_block();
        self.live[start.0 as usize] = true;
        self.switch_to(start);
        self.drop_entry(d);
        self.goto(next);
        if let DropEntry::Rest(_, _, pat) = d {
            self.pads.keyed_pats.push(pat.clone());
        }
        self.pads.cache.insert(key.clone(), start);
        start
    }

    /// The links of an object being dropped, from its field `from` on: one per field that needs
    /// a drop, and one that frees it. The drop of each field enters the one chain at the field
    /// after it; a link that dropped all the rest would repeat every later field's drop in each.
    fn object_links(
        &mut self,
        key: &mut String,
        (p, ty, from): (&vir::Place, TyId, u32),
        mut next: BlockId,
    ) -> BlockId {
        let tys = self.cx.part_types(ty);
        let end = tys.len() as u32;
        let mut parts: Vec<u32> = (from..end)
            .filter(|&i| self.cx.needs_drop(tys[i as usize]))
            .collect();
        parts.push(end);
        // A field's link leads to those after it, so its key needn't name them.
        let outer = key.len();
        let first = DropEntry::Disposing(p.clone(), ty, parts[0]);
        let mut known = key.clone();
        self.entry_key(&first, &mut known);
        known.push(';');
        if let Some(&b) = self.pads.cache.get(&known) {
            *key = known;
            return b;
        }
        for &i in parts.iter().rev() {
            key.truncate(outer);
            next = self.link(key, &DropEntry::Disposing(p.clone(), ty, i), next);
        }
        next
    }

    /// Emits `poll`, the poll of an `await`'s pending child, which no scope owns (the cancel
    /// block of the suspension drops it): a pad of a call in it drops the child with
    /// `drop_child` before what the scopes own. A poll that unwinds would otherwise leave the
    /// awaited future, and a join's other children, never dropped (#2818).
    pub(super) fn awaiting<R>(
        &mut self,
        drop_child: Awaited,
        poll: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let outer = self.pads.awaited.replace(drop_child);
        let r = poll(self);
        self.pads.awaited = outer;
        r
    }

    /// The block ending every pad: `velt_eh_resume()`.
    fn resume_block(&mut self) -> BlockId {
        if let Some(b) = self.pads.resume {
            return b;
        }
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        self.switch_to(b);
        let (params, ret) = eh::resume_signature();
        let id = self.cx.extern_sym(eh::RESUME, params, ret, true);
        self.call(vir::Callee::Extern(id), vec![], None, true);
        self.pads.resume = Some(b);
        b
    }

    /// The block ending a state machine's pads: the state is marked finished (`mark_unwound`),
    /// its values dropped by the links before, then the unwind goes on. The frame that holds
    /// the state drops it as a finished one, which does nothing; a later `next()` of a
    /// generator is done.
    fn machine_resume_block(&mut self) -> BlockId {
        let releasing = usize::from(self.context_releasing());
        if let Some(b) = self.pads.machine_resume[releasing] {
            return b;
        }
        let resume = self.resume_block();
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        self.switch_to(b);
        self.context_unwound();
        self.mark_unwound();
        self.goto(resume);
        self.pads.machine_resume[releasing] = Some(b);
        b
    }

    /// Is a pad, a drop or an awaited poll being lowered, whose pads own more than the scopes?
    pub(super) fn pads_busy(&self) -> bool {
        let p = &self.pads;
        p.inside || p.awaited.is_some() || !p.popped.is_empty() || !p.dropping.is_empty()
    }

    /// Whether dropping `d` now emits code (`drop_entry`): a local only when it is a cell, has
    /// a drop flag or is statically initialized; every other entry always.
    pub(super) fn drops_something(&self, d: &DropEntry) -> bool {
        match d {
            DropEntry::Local(id) if self.pads.dropping.contains(id) => false,
            DropEntry::Local(id) => {
                let i = &self.info[id.0 as usize];
                i.cell || i.flag.is_some() || i.state == LState::Init
            }
            _ => true,
        }
    }

    /// Adds what the code dropping `d` now depends on to `key`. Asked for every entry of every call
    /// that may unwind: keys are only compared, so nothing is formatted that a letter tells.
    pub(super) fn entry_key(&self, d: &DropEntry, key: &mut String) {
        // Writing to a string never fails.
        let _ = match d {
            DropEntry::Local(id) => {
                let i = &self.info[id.0 as usize];
                key.push('L');
                push_number(key, id.0);
                key.push(match i.state {
                    LState::Uninit => 'u',
                    LState::Init => 'i',
                    LState::Moved => 'm',
                });
                key.push(if i.cell { 'c' } else { '-' });
                key.push(if i.gen.is_some() { 'g' } else { '-' });
                if let Some(flag) = i.flag {
                    key.push('f');
                    push_number(key, flag.0);
                }
                for &f in &i.moved_fields {
                    key.push(',');
                    push_number(key, f);
                }
                Ok(())
            }
            DropEntry::Temp(p, ty) => write!(key, "T{p}:{}", ty.0),
            DropEntry::HalfBuilt(p, ty) => write!(key, "H{p}:{}", ty.0),
            DropEntry::Framed(p, ty) => write!(key, "B{p}:{}", ty.0),
            DropEntry::Disposing(p, ty, from) => write!(key, "D{p}:{}:{from}", ty.0),
            DropEntry::Flagged(p, ty, flag) => write!(key, "F{p}:{}:{}", ty.0, flag.0),
            DropEntry::Rest(p, ty, pat) => {
                write!(key, "R{p}:{}:{:p}", ty.0, std::rc::Rc::as_ptr(pat))
            }
            DropEntry::ConsumedArray { arr, next, elem } => {
                write!(key, "C{arr}:{}:{}", next.0, elem.0)
            }
            // `own_run` registers one run per key local, made once, so the local names it.
            DropEntry::Run(run, ..) => write!(key, "X{}:{}", run.0, self.cancelling),
        };
    }
}

/// Adds `n` in decimal to `key`.
fn push_number(key: &mut String, n: u32) {
    if n >= 10 {
        push_number(key, n / 10);
    }
    key.push(char::from(b'0' + (n % 10) as u8));
}
