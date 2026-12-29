//! Interference of spilled locals, so the state layout can overlap the ones whose values are
//! never needed at the same time (e.g. the embedded child states of two consecutive awaits):
//! smaller states mean fewer bytes copied when a task is spawned or a promise boxed.
//!
//! A local *occupies* its storage at a program point when it is **live** there (before or
//! after the instruction) and **maybe written** (on the semantic CFG, so values held across a
//! suspension count at the suspension). Two spilled locals interfere when both occupy their
//! storage at some instruction, or one is written while the other occupies its storage.
//!
//! Liveness is *extended through pointers*: any access of a local `q` also uses every local
//! whose address `q` may hold (transitively, by the points-to sets), so a value reached only
//! through a pointer (an embedded child state polled via `&child`, an out-pointer result)
//! stays live while the pointer is in use. Writes through pointers are covered too: the
//! pointee was address-taken (counted as maybe written) and is live at the write.
//!
//! The constructor writes every input before the state starts, also one whose argument the body
//! never reads (`q = p * 2` before any use of `q`): the inputs interfere with each other.
//!
//! Every fact here is per local, so all sets range over the [`Universe`] of the spilled
//! locals only: the cost is instructions × spilled locals, not instructions × locals.

use rustc_hash::FxHashMap;

use super::flow::{
    components, ends_value, has_deref, maybe_written, semantic_edges, Acc, Accesses, Bits, Susp,
    Universe,
};
use super::pts::{reach, Set};
use crate::lower::successors;
use crate::vir::Function;

#[cfg(test)]
thread_local! {
    /// Interference rows grown by [`interference`], which tests bound.
    pub(super) static ROW_UNIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Units made by [`interference`].
    pub(super) static UNITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Blocks visited by [`live_out`].
    pub(super) static LIVE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Which spilled locals interfere, over the universe of the spilled locals. Each pair is kept
/// in one of the two locals' sets (see [`interference`]); [`Interference::conflict`] is symmetric.
pub(super) struct Interference {
    pub(super) u: Universe,
    pub(super) sets: Vec<Bits>,
}

impl Interference {
    /// Do spilled locals `a` and `b` interfere? A pair is recorded in the set of the one that
    /// became occupied second (see [`interference`]), so both sets are asked.
    pub(super) fn conflict(&self, a: usize, b: usize) -> bool {
        match (self.u.index(a), self.u.index(b)) {
            (Some(i), Some(j)) => self.sets[i].get(j) || self.sets[j].get(i),
            _ => false,
        }
    }

    /// Spilled local `a` interferes with every other spilled local.
    pub(super) fn conflict_all(&mut self, a: usize) {
        if let Some(i) = self.u.index(a) {
            (0..self.sets.len()).for_each(|j| self.sets[i].set(j));
        }
    }
}

pub(super) fn interference(
    f: &Function,
    accs: &Accesses,
    pts: &[Set],
    spilled: &Bits,
    s: &Susp,
    starts: &Bits,
) -> Interference {
    let u = Universe::of_set(f.locals.len(), spilled);
    let n = u.len();
    let units = Units::of(accs, pts, &u, starts, f.blocks.len());
    let live_out = live_out(f, &units, &s.extra, n);
    let (written_in, goes_on) = written_in(f, accs, s, &u);
    let mut interf = vec![Bits::new(n); n];
    // What each unit of a block starts and ends, noted going back through it, and where each unit's
    // begin; those that become occupied at a unit.
    let (mut born, mut ended, mut marks) = (vec![], vec![], vec![]);
    let mut fresh: Vec<u32> = vec![];
    for (b, mut live) in live_out.into_iter().enumerate() {
        for unit in units.block(b).rev() {
            marks.push((born.len(), ended.len()));
            units.back(unit, &mut live, |x| born.push(x), |x| ended.push(x as u32));
        }
        // Now forward: `live` and the locals that occupy their storage, stepped by what changes.
        // Every pair of those that did at the unit before is recorded already, so a unit records only
        // the pairs with a local new there. (Recording all pairs at every unit cost units × occupied
        // × spilled, and a set of its own for each unit was most of what is left.)
        let mut occ = live.clone();
        occ.intersect(&written_in[b]);
        if !goes_on[b] {
            fresh.extend(occ.iter().map(|x| x as u32));
        }
        for unit in units.block(b) {
            let (from, till) = marks.pop().unwrap_or_default();
            // Live before or after it, and written; or written by it, whoever reads that.
            for &does in units.of_unit(unit) {
                let (Does::Write(x) | Does::Kill(x) | Does::Addr(x)) = does else {
                    continue;
                };
                let there = !matches!(does, Does::Addr(_)) || live.get(x as usize);
                if there && !occ.get(x as usize) {
                    occ.set(x as usize);
                    fresh.push(x);
                }
            }
            for x in fresh.drain(..) {
                #[cfg(test)]
                ROW_UNIONS.with(|r| r.set(r.get() + 1));
                interf[x as usize].union(&occ);
            }
            ended[till..].iter().for_each(|&x| live.unset(x as usize));
            born.drain(from..).for_each(|x| live.set(x as usize));
            for x in ended.drain(till..) {
                if !live.get(x as usize) {
                    occ.unset(x as usize);
                }
            }
            for &does in units.of_unit(unit) {
                if let Does::Write(x) | Does::Kill(x) = does {
                    if !live.get(x as usize) {
                        occ.unset(x as usize);
                    }
                }
            }
        }
    }
    inputs_apart(&mut interf, &u, s);
    Interference { u, sets: interf }
}

/// The inputs interfere with each other (module docs).
pub(super) fn inputs_apart(interf: &mut [Bits], u: &Universe, s: &Susp) {
    let inputs = u.project(&s.inputs);
    for i in inputs.iter() {
        interf[i].union(&inputs);
    }
}

/// What a statement or terminator does to a spilled local, by its number in the universe.
#[derive(Clone, Copy)]
enum Does {
    /// Reads it, directly, through a pointer or as the pointee of a pointer used here.
    Use(u32),
    /// Uses every local of [`Units::reached`]`[i]`.
    Reach(u32),
    /// Writes a part of it.
    Write(u32),
    /// Overwrites its whole value.
    Kill(u32),
    /// Takes its address.
    Addr(u32),
}

/// So many locals a pointer may reach are listed one by one.
const FEW: usize = 4;

/// What the locals that hold addresses reach, of the spilled ones.
#[derive(Clone, Copy)]
enum Reached {
    Few([u32; FEW], usize),
    Many(u32),
}

/// The units of every block, in order, that touch a spilled local, and each block's last one (the
/// terminator) always. The others change nothing: none is occupied at one that is not at the unit
/// after it. What lives through it is live before the next, which either uses it or has it live after
/// too, and nothing is written in between.
///
/// Most statements touch no spilled local and few touch more than two, so each has a list.
struct Units {
    does: Vec<Does>,
    /// Where each unit begins in `does`, and the end.
    units: Vec<u32>,
    /// Where each block's units begin in `units`, and the end.
    blocks: Vec<usize>,
    reached: Vec<Bits>,
}

impl Units {
    fn of(accs: &Accesses, pts: &[Set], u: &Universe, starts: &Bits, blocks: usize) -> Units {
        let mut out = Units {
            does: vec![],
            units: vec![],
            blocks: Vec::with_capacity(blocks + 1),
            reached: vec![],
        };
        let mut memo = FxHashMap::default();
        for b in 0..blocks {
            out.blocks.push(out.units.len());
            let units = accs.units(b);
            let last = units.len() - 1;
            for (i, accs) in units.enumerate() {
                let from = out.does.len();
                for a in accs {
                    out.access(a, pts, u, &mut memo, starts);
                }
                if i == last || out.does.len() != from {
                    #[cfg(test)]
                    UNITS.with(|c| c.set(c.get() + 1));
                    out.units.push(from as u32);
                }
            }
        }
        out.blocks.push(out.units.len());
        out.units.push(out.does.len() as u32);
        out
    }

    fn access(
        &mut self,
        a: &Acc,
        pts: &[Set],
        u: &Universe,
        memo: &mut FxHashMap<usize, Reached>,
        starts: &Bits,
    ) {
        let (Acc::Read(p) | Acc::Addr(p) | Acc::Write(p)) = a;
        let q = p.local.0 as usize;
        let own = u.index(q).map(|i| i as u32);
        if let Acc::Write(_) = a {
            if !has_deref(p) {
                let whole = ends_value(p, starts);
                let does = own.map(|i| if whole { Does::Kill(i) } else { Does::Write(i) });
                return self.does.extend(does);
            }
        }
        match pts[q].is_empty() {
            true => self.does.extend(own.map(Does::Use)),
            false => match *memo.entry(q).or_insert_with(|| self.reach(q, pts, u)) {
                Reached::Few(all, n) => self.does.extend(all[..n].iter().map(|&i| Does::Use(i))),
                Reached::Many(i) => self.does.push(Does::Reach(i)),
            },
        }
        if let (Acc::Addr(_), false) = (a, has_deref(p)) {
            self.does.extend(own.map(Does::Addr));
        }
    }

    fn reach(&mut self, q: usize, pts: &[Set], u: &Universe) -> Reached {
        let all = reach(pts, q);
        let (mut few, mut n) = ([0; FEW], 0);
        for i in all.iter().filter_map(|y| u.index(y)) {
            if n < FEW {
                few[n] = i as u32;
            }
            n += 1;
        }
        if n <= FEW {
            return Reached::Few(few, n);
        }
        let mut set = Bits::new(u.len());
        (all.iter().filter_map(|y| u.index(y))).for_each(|i| set.set(i));
        self.reached.push(set);
        Reached::Many(self.reached.len() as u32 - 1)
    }

    /// The units of block `b`.
    fn block(&self, b: usize) -> std::ops::Range<usize> {
        self.blocks[b]..self.blocks[b + 1]
    }

    fn of_unit(&self, unit: usize) -> &[Does] {
        &self.does[self.units[unit] as usize..self.units[unit + 1] as usize]
    }

    /// `live`, the locals live after `unit`, becomes those live before it, `uses ∪ (live − kills)`:
    /// operands are read before the destination is written. Tells the locals whose value starts here
    /// (`born`: killed, and live after) and those that were not live after (`ended`).
    fn back(
        &self,
        unit: usize,
        live: &mut Bits,
        mut born: impl FnMut(u32),
        mut ended: impl FnMut(usize),
    ) {
        let does = self.of_unit(unit);
        for &d in does {
            if let Does::Kill(x) = d {
                if live.get(x as usize) {
                    live.unset(x as usize);
                    born(x);
                }
            }
        }
        for &d in does {
            match d {
                Does::Use(x) if !live.get(x as usize) => {
                    live.set(x as usize);
                    ended(x as usize);
                }
                Does::Reach(i) => live.union_telling(&self.reached[i as usize], &mut ended),
                _ => {}
            }
        }
    }
}

/// Extended live-out set of every block over the CFG plus the suspension edges.
fn live_out(f: &Function, units: &Units, extra: &[(usize, usize)], n: usize) -> Vec<Bits> {
    let nb = f.blocks.len();
    let mut succs: Vec<Vec<usize>> = f
        .blocks
        .iter()
        .map(|blk| successors(&blk.term).iter().map(|s| s.0 as usize).collect())
        .collect();
    for &(from, to) in extra {
        succs[from].push(to);
    }
    let mut preds: Vec<Vec<usize>> = vec![vec![]; nb];
    for (b, ss) in succs.iter().enumerate() {
        for &s in ss {
            preds[s].push(b);
        }
    }
    let mut live_in = vec![Bits::new(n); nb];
    let mut out = vec![Bits::new(n); nb];
    // A worklist, each block after those it goes on to: a block is visited again only when a
    // successor's live-in set grew (sweeping every block until nothing changed cost sweeps ×
    // instructions). Not in the order of their numbers: the links that exits share
    // (error_exits.rs) go on to blocks made before them, a chain as long as what is alive.
    let (mut queued, mut seen) = (vec![true; nb], vec![false; nb]);
    let mut live = Bits::new(n);
    let mut work: std::collections::VecDeque<usize> =
        (components(&succs).into_iter()).flatten().collect();
    while let Some(b) = work.pop_front() {
        #[cfg(test)]
        LIVE_VISITS.with(|v| v.set(v.get() + 1));
        queued[b] = false;
        // (Both only grow.)
        let mut more = !std::mem::replace(&mut seen[b], true);
        for &s in &succs[b] {
            more |= out[b].union(&live_in[s]);
        }
        if !more {
            continue;
        }
        live.assign(&out[b]);
        for u in units.block(b).rev() {
            units.back(u, &mut live, |_| {}, |_| {});
        }
        if live != live_in[b] {
            live_in[b].assign(&live);
            for &p in &preds[b] {
                if !queued[p] {
                    queued[p] = true;
                    work.push_back(p);
                }
            }
        }
    }
    out
}

/// Maybe-written set at the start of every block (semantic CFG, seeded with the inputs), and whether
/// a block only goes on from one other: what occupies its storage at its start did at the other's end.
pub(super) fn written_in(
    f: &Function,
    accs: &Accesses,
    s: &Susp,
    u: &Universe,
) -> (Vec<Bits>, Vec<bool>) {
    let out = maybe_written(f, accs, s, u);
    let mut ins = vec![Bits::new(u.len()); f.blocks.len()];
    // The one block each goes on from: none known, or several.
    let (mut from_one, mut several) = (vec![None; f.blocks.len()], vec![false; f.blocks.len()]);
    let inputs = u.project(&s.inputs);
    for &b in &s.starts {
        ins[b].union(&inputs);
    }
    for (from, to) in semantic_edges(f, &s.extra) {
        ins[to].union(&out[from]);
        several[to] |= from_one[to].replace(from).is_some();
    }
    // (A start's inputs were written by none.)
    s.starts.iter().for_each(|&b| several[b] = true);
    for (from, _) in from_one.iter_mut().zip(several).filter(|(_, x)| *x) {
        *from = None;
    }
    cut_rings(&mut from_one);
    (ins, from_one.iter().map(|from| from.is_some()).collect())
}

/// Blocks that go on from each other in a ring, which nothing enters: one of them is taken as going
/// on from none, or what occupies its storage all the way round would be noted at no block.
fn cut_rings(from_one: &mut [Option<usize>]) {
    let mut walk = vec![usize::MAX; from_one.len()];
    for start in 0..from_one.len() {
        let mut at = start;
        while walk[at] == usize::MAX {
            walk[at] = start;
            match from_one[at] {
                Some(from) => at = from,
                None => break,
            }
        }
        // Back at a block of this walk: a ring (or the walk's end, which goes on from none).
        if walk[at] == start {
            from_one[at] = None;
        }
    }
}
