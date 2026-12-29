//! Tests of one key against many names, as the glue of an `any`'s members makes them (`k in x`, a
//! read, a write, a call by a key): one search of a static table (std's `strAmong`) and one switch.
//!
//! [`FnLower::on_key`] is asked for one name at a time, and a type has a test for each of its
//! members and for each name of its JavaScript prototype, for each thing an `any` can do. In glue,
//! tests of the same key that follow one another with nothing between them are kept as a [`Chain`]
//! and written when the function is finished: few as one comparison each, more as a table. The names
//! are searched in the order they were asked for. Names with the same answer share its block.
//!
//! The table is for debug builds, where each comparison is a call: smaller code, made faster. LLVM
//! writes a comparison with a known name as a test of the length and of a few bytes, and a read of
//! one of the first members ends there, so a release build compares them one by one.

use rustc_hash::FxHashMap;

use super::hook_calls::{self as hooks, ty, HookTy};
use super::{cint, Cx, FnLower};
use crate::vir::{
    self, BlockId, Const, Operand, Place, Rvalue, StaticData, StaticId, Terminator, Ty,
};

/// The most names that are compared one by one.
const FEW: usize = 3;

/// The size of a row (std/lang/hooks/str_key.velt `strAmong`).
const ROW: usize = 16;

/// Tests of `key` one after the other: from the end of block `head`, to the block of the first name
/// it is, or to `none`.
#[derive(Debug)]
pub(super) struct Chain {
    key: vir::Local,
    head: BlockId,
    names: Vec<(String, BlockId)>,
    none: BlockId,
}

impl Cx<'_> {
    /// The table of `rows`: each a name and its number.
    fn key_table(&mut self, rows: Vec<(String, u32)>) -> StaticId {
        if let Some(&id) = self.key_tables.get(&rows) {
            return id;
        }
        let mut bytes = vec![0u8; ROW * rows.len()];
        let mut relocs = vec![];
        for (i, (name, number)) in rows.iter().enumerate() {
            let at = ROW * i;
            bytes[at + 8..at + 12].copy_from_slice(&(name.len() as u32).to_le_bytes());
            bytes[at + 12..at + 16].copy_from_slice(&number.to_le_bytes());
            // Never empty data: the address must be valid for "" too.
            let text = match name.as_str() {
                "" => vec![0],
                n => n.as_bytes().to_vec(),
            };
            relocs.push((at as u32, Const::Static(self.static_bytes(text, 1))));
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes,
            align: 8,
            relocs,
            ..Default::default()
        });
        self.key_tables.insert(rows, id);
        id
    }
}

impl FnLower<'_, '_> {
    /// Branch on `key == name`: the current block becomes the matching one; returns the block
    /// to continue in when it does not match.
    pub(super) fn on_key(&mut self, key: vir::Local, name: &str) -> BlockId {
        self.on_keys(key, [name])
    }

    /// [`Self::on_key`] for any of `names`.
    pub(super) fn on_keys<'n>(
        &mut self,
        key: vir::Local,
        names: impl IntoIterator<Item = &'n str>,
    ) -> BlockId {
        let mut names = names.into_iter().peekable();
        let yes = self.new_block();
        if names.peek().is_none() {
            // No key is one of them: on where this is, and `yes` is not reached.
            return self.no_key(yes);
        }
        if !self.glue || self.dead() {
            let no = self.new_block();
            for name in names {
                let next = self.new_block();
                let is = self.key_is(key, name);
                self.branch(is, yes, next);
                self.switch_to(next);
            }
            self.goto(no);
            self.switch_to(yes);
            return no;
        }
        let cur = self.cur;
        let empty = self.blocks[cur.0 as usize].0.is_empty();
        let goes_on = |c: &Chain| c.none == cur && c.key == key && empty;
        if !self.key_chains.last().is_some_and(goes_on) {
            let none = self.new_block();
            // Rewritten when the function is finished (`Self::write_key_chains`).
            self.goto(none);
            self.key_chains.push(Chain {
                key,
                head: cur,
                names: vec![],
                none,
            });
        }
        let Some(chain) = self.key_chains.last_mut() else {
            super::ice("no chain of keys")
        };
        (chain.names).extend(names.map(|n| (n.to_string(), yes)));
        let none = chain.none;
        self.live[yes.0 as usize] = true;
        self.switch_to(yes);
        none
    }

    /// [`Self::on_keys`] of no name: goes on in the block returned; the current one, `yes`, is dead.
    fn no_key(&mut self, yes: BlockId) -> BlockId {
        let next = self.new_block();
        self.goto(next);
        self.switch_to(yes);
        next
    }

    /// TRIAL: the most names compared one by one here. `VELT_KEY_TABLES=<n>`: a release build has
    /// tables too, in the glue of `in`, `delete` and a member's own-ness, from more than `n` names on.
    fn few_names(&self) -> usize {
        if self.cx.finds_keys_in_tables {
            return FEW;
        }
        let asked = std::env::var("VELT_KEY_TABLES").ok().and_then(|v| v.parse().ok());
        match asked {
            Some(n) if self.rare_keys => n,
            _ => usize::MAX,
        }
    }

    /// Writes the tests of the chains, when all else of the function is.
    pub(super) fn write_key_chains(&mut self) {
        if self.key_chains.is_empty() {
            return;
        }
        self.share_tails();
        for chain in std::mem::take(&mut self.key_chains) {
            let head = chain.head.0 as usize;
            self.blocks[head].1 = None;
            self.loc = self.block_locs[head].1.take();
            self.switch_to(chain.head);
            if chain.names.len() <= self.few_names() {
                let last = chain.names.len().saturating_sub(1);
                for (i, (name, yes)) in chain.names.iter().enumerate() {
                    let next = match i == last {
                        true => chain.none,
                        false => self.new_block(),
                    };
                    let is = self.key_is(chain.key, name);
                    self.branch(is, *yes, next);
                    self.switch_to(next);
                }
                continue;
            }
            // A number for each block, from 1 on.
            let mut blocks: Vec<BlockId> = vec![];
            let mut rows = vec![];
            for (name, yes) in chain.names {
                let at = (blocks.iter().position(|b| *b == yes)).unwrap_or(blocks.len());
                if at == blocks.len() {
                    blocks.push(yes);
                }
                rows.push((name, at as u32 + 1));
            }
            let n = rows.len();
            let table = Operand::Const(Const::Static(self.cx.key_table(rows)), Ty::Ptr);
            let table = self.rvalue_temp(Ty::U64, Rvalue::Cast(table, Ty::U64));
            let key = ty::Str::arg(Operand::Copy(Place::local(chain.key)));
            let n = ty::USize::arg(cint(n as i128, Ty::U64));
            let which = hooks::str_among(self, key, ty::USize::arg(table), n)
                .emit(self)
                .op();
            self.terminate(Terminator::Switch {
                value: which,
                cases: (blocks.into_iter().zip(1..)).map(|(b, i)| (i, b)).collect(),
                default: chain.none,
            });
        }
    }

    /// One block for all that do the same without a value of their own: return a constant, or make
    /// a call of the function's parameters and go on to the same block. A type's members have many
    /// of them (a member that isn't there, a value dropped and a status).
    fn share_tails(&mut self) {
        let mut to: Vec<BlockId> = (0..self.blocks.len() as u32).map(BlockId).collect();
        // Those that return first, then those that go on to them.
        for _ in 0..3 {
            let mut firsts: FxHashMap<(u32, u32), Vec<usize>> = FxHashMap::default();
            let mut any = false;
            for (at, (stmts, term)) in self.blocks.iter().enumerate() {
                if !self.live[at] || !stmts.is_empty() {
                    continue;
                }
                let kind = match term {
                    Some(Terminator::Return(Operand::Const(..))) => (u32::MAX, u32::MAX),
                    Some(Terminator::Call {
                        callee: vir::Callee::Func(f),
                        next,
                        ..
                    }) => (f.0, next.0),
                    _ => continue,
                };
                let same = firsts.entry(kind).or_default();
                match same.iter().find(|&&b| self.blocks[b].1 == *term) {
                    Some(&first) => {
                        to[at] = BlockId(first as u32);
                        self.live[at] = false;
                        any = true;
                    }
                    None => same.push(at),
                }
            }
            if !any {
                break;
            }
            for (_, term) in &mut self.blocks {
                if let Some(t) = term.take() {
                    *term = Some(super::cfg::remap_term(t, |b| to[b.0 as usize]));
                }
            }
        }
        let heads: Vec<BlockId> = self.key_chains.iter().map(|c| c.head).collect();
        for chain in &mut self.key_chains {
            chain.none = to[chain.none.0 as usize];
            for (_, yes) in &mut chain.names {
                *yes = to[yes.0 as usize];
                // One that only goes on to another block is that one. (A head does so for now.)
                if heads.contains(yes) {
                    continue;
                }
                let (stmts, term) = &self.blocks[yes.0 as usize];
                if let (true, Some(Terminator::Goto(on))) = (stmts.is_empty(), term) {
                    let on = *on;
                    self.live[yes.0 as usize] = false;
                    *yes = on;
                }
            }
        }
    }
}
