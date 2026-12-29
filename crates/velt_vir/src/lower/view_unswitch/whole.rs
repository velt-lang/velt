//! What versioning asks of the whole function, once for each loop and run it copies: made once, and
//! grown by the blocks each copy adds. A function with hundreds of runs would be read hundreds of times.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{stmt_locals, term_locals};
use crate::lower::cfg::successors;
use crate::lower::FnLower;
use crate::vir::{self, BlockId, Local, Operand, Place, Proj, Rvalue, Terminator};

thread_local! {
    /// Blocks read and mentions looked through (`VELT_LOWER_PROFILE`; a test bounds it).
    static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The steps since the last call (and start counting again).
pub(in crate::lower) fn take_steps() -> usize {
    STEPS.with(|n| n.replace(0))
}

fn step() {
    STEPS.with(|n| n.set(n.get() + 1));
}

/// The function's blocks and locals, as versioning asks for them.
#[derive(Default)]
pub(super) struct Whole {
    /// Per local: the blocks that mention it, in order.
    mentions: FxHashMap<Local, Vec<BlockId>>,
    /// Per block: those that jump to it (one that no longer does may be left).
    before: Vec<Vec<BlockId>>,
    /// The locals whose own address is taken.
    pub(super) addressed: FxHashSet<Local>,
    /// Per local: in how many places it is assigned.
    sites: FxHashMap<Local, u32>,
    /// Per local assigned as a whole: the locals its (last) assignment reads.
    pub(super) reads: FxHashMap<Local, Vec<Local>>,
    /// The blocks read so far: all below it.
    read: usize,
}

impl Whole {
    /// The blocks that may jump to `b`.
    pub(super) fn before(&self, b: BlockId) -> &[BlockId] {
        self.before.get(b.0 as usize).map_or(&[], Vec::as_slice)
    }

    /// Does a block for which `there` holds mention `l`?
    pub(super) fn mentioned(&self, l: Local, there: impl Fn(BlockId) -> bool) -> bool {
        let mut mentions = self.mentions.get(&l).into_iter().flatten();
        mentions.any(|&b| {
            step();
            there(b)
        })
    }

    /// Is `l`, no parameter and not addressed, assigned in one place only?
    pub(super) fn once(&self, l: Local, params: usize) -> bool {
        l.0 as usize >= params && self.sites.get(&l) == Some(&1) && !self.addressed.contains(&l)
    }

    /// `from` jumps to `to` too.
    fn jumps(&mut self, from: BlockId, to: BlockId) {
        let to = to.0 as usize;
        if self.before.len() <= to {
            self.before.resize_with(to + 1, Vec::new);
        }
        self.before[to].push(from);
    }

    fn assigned(&mut self, p: &Place, from: Vec<Local>) {
        if !matches!(p.proj.first(), Some(Proj::Deref(_))) {
            *self.sites.entry(p.local).or_default() += 1;
        }
        if p.proj.is_empty() {
            self.reads.insert(p.local, from);
        }
    }

    fn block(&mut self, b: BlockId, stmts: &[vir::Stmt], term: Option<&Terminator>) {
        step();
        let mentions = &mut self.mentions;
        let mut note = |l: &mut Local| {
            let bs = mentions.entry(*l).or_default();
            if bs.last() != Some(&b) {
                bs.push(b);
            }
        };
        stmts
            .iter()
            .for_each(|s| stmt_locals(&mut s.clone(), &mut note));
        term.iter()
            .for_each(|t| term_locals(&mut (*t).clone(), &mut note));
        let locals = |os: &[&Operand]| -> Vec<Local> {
            let local = |o: &&Operand| match o {
                Operand::Copy(p) => Some(p.local),
                Operand::Const(..) => None,
            };
            os.iter().filter_map(local).collect()
        };
        for s in stmts {
            let vir::Stmt::Assign(p, rv) = s else {
                continue;
            };
            let from = match rv {
                Rvalue::Use(o) | Rvalue::Unary(_, o) | Rvalue::Cast(o, _) => locals(&[o]),
                Rvalue::Binary(_, a, b) => locals(&[a, b]),
                Rvalue::AddrOf(_) | Rvalue::Aggregate(..) | Rvalue::Intrinsic(..) => vec![],
            };
            self.assigned(p, from);
            if let Rvalue::AddrOf(a) = rv {
                if !matches!(a.proj.first(), Some(Proj::Deref(_))) {
                    self.addressed.insert(a.local);
                }
            }
        }
        let Some(t) = term else { return };
        if let Terminator::Call {
            dest: Some(p),
            args,
            ..
        } = t
        {
            self.assigned(p, locals(&args.iter().collect::<Vec<_>>()));
        }
        successors(t).into_iter().for_each(|s| self.jumps(b, s));
    }
}

impl FnLower<'_, '_> {
    /// Reads the blocks `whole` has not read yet: all at first, then those a copy added.
    pub(super) fn read_whole(&self, whole: &mut Whole) {
        for i in whole.read..self.blocks.len() {
            let (stmts, term) = &self.blocks[i];
            whole.block(BlockId(i as u32), stmts, term.as_ref());
        }
        whole.read = self.blocks.len();
    }

    /// Lets every live block below `end` that jumps to `h`, but for those `inside`, jump to `entry`.
    pub(super) fn enter_by(
        &mut self,
        whole: &mut Whole,
        (h, entry): (BlockId, BlockId),
        inside: &FxHashSet<BlockId>,
        end: usize,
    ) {
        for b in whole.before(h).to_vec() {
            let i = b.0 as usize;
            if i >= end || !self.live[i] || inside.contains(&b) {
                continue;
            }
            if let Some(t) = self.blocks[i].1.take() {
                let t = crate::lower::cfg::remap_term(t, |s| if s == h { entry } else { s });
                self.blocks[i].1 = Some(t);
                whole.jumps(b, entry);
            }
        }
    }
}
