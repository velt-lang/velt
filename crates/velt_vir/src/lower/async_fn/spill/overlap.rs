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
    /// Units made, by [`interference`] and its reference.
    pub(super) static UNITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Blocks visited by [`live_out`].
    pub(super) static LIVE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Which spilled locals interfere, over the universe of the spilled locals. Each pair is kept
/// in one of the two locals' sets (see [`interference`]); [`Interference::conflict`] is symmetric.
pub(super) struct Interference {
    u: Universe,
    sets: Vec<Bits>,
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
    let mut reach = Reach {
        pts,
        u: &u,
        memo: FxHashMap::default(),
    };
    let units: Vec<Vec<Unit>> = (0..f.blocks.len())
        .map(|b| touching_units(accs, b, &mut reach, starts))
        .collect();
    let live_out = live_out(f, &units, &s.extra, n);
    let written_in = written_in(f, accs, s, &u);
    let mut interf = vec![Bits::new(n); n];
    for (b, us) in units.iter().enumerate() {
        // What is live after each unit, the last first (one set per unit, kept), with `live`
        // stepped through the units in place: a set allocated per unit here and in the loop
        // below was the larger part of lowering's allocations (bit sets of async functions).
        let mut after: Vec<Bits> = Vec::with_capacity(us.len());
        let mut live = live_out[b].clone();
        for u in us.iter().rev() {
            after.push(live.clone());
            live.minus(&u.kills);
            live.union(&u.uses);
        }
        after.reverse();
        let mut w = written_in[b].clone();
        // The locals occupying their storage at the previous unit of the block: every pair of
        // them is recorded already, so a unit records only the pairs with a local new there.
        // (Recording all pairs at every unit cost units × occupied × spilled.)
        let mut prev = Bits::new(n);
        for (u, mut occ) in us.iter().zip(after) {
            // `live_before(after) ∪ after` is `(after − kills) ∪ uses ∪ after`: `after ∪ uses`.
            occ.union(&u.uses);
            w.union(&u.writes);
            w.union(&u.addrs);
            occ.intersect(&w);
            occ.union(&u.writes);
            for x in occ.iter().filter(|&x| !prev.get(x)) {
                #[cfg(test)]
                ROW_UNIONS.with(|r| r.set(r.get() + 1));
                interf[x].union(&occ);
            }
            prev = occ;
        }
    }
    inputs_apart(&mut interf, &u, s);
    Interference { u, sets: interf }
}

/// The inputs interfere with each other (module docs).
fn inputs_apart(interf: &mut [Bits], u: &Universe, s: &Susp) {
    let inputs = u.project(&s.inputs);
    for i in inputs.iter() {
        interf[i].union(&inputs);
    }
}

/// Accesses of one statement or terminator, summarized over the spilled locals.
struct Unit {
    /// Locals read (directly, through a pointer, or as pointees of a pointer used here).
    uses: Bits,
    /// Locals whose whole value is overwritten.
    kills: Bits,
    /// Locals written directly (whole or part).
    writes: Bits,
    /// Locals whose address is taken.
    addrs: Bits,
}

impl Unit {
    /// `uses ∪ (live_after − kills)`: operands are read before the destination is written.
    /// `interference` steps its sets in place; the reference it is tested against uses this.
    #[cfg(test)]
    fn live_before(&self, after: &Bits) -> Bits {
        let mut l = after.clone();
        l.minus(&self.kills);
        l.union(&self.uses);
        l
    }
}

/// `reach(q)` restricted to the universe, memoized for the locals that hold addresses.
struct Reach<'a> {
    pts: &'a [Set],
    u: &'a Universe,
    memo: FxHashMap<usize, Bits>,
}

impl Reach<'_> {
    /// `into |= reach(q) ∩ universe`.
    fn add(&mut self, q: usize, into: &mut Bits) {
        if self.pts[q].is_empty() {
            if let Some(i) = self.u.index(q) {
                into.set(i);
            }
            return;
        }
        let (pts, u) = (self.pts, self.u);
        let r = self.memo.entry(q).or_insert_with(|| {
            let mut r = Bits::new(u.len());
            for y in reach(pts, q).iter() {
                if let Some(i) = u.index(y) {
                    r.set(i);
                }
            }
            r
        });
        into.union(r);
    }

    /// May the access `a` change a [`Unit`]: is its local spilled, or can it hold an address?
    fn touches(&self, a: &Acc) -> bool {
        let (Acc::Read(p) | Acc::Addr(p) | Acc::Write(p)) = a;
        let q = p.local.0 as usize;
        self.u.index(q).is_some() || !self.pts[q].is_empty()
    }
}

/// The units of block `b` in order that touch a spilled local, and the last one (the terminator)
/// always. The others change nothing: none is occupied at one that is not at the unit after it.
/// What lives through it is live before the next, which either uses it or has it live after too,
/// and nothing is written in between. Most statements touch no spilled local.
fn touching_units(accs: &Accesses, b: usize, reach: &mut Reach, starts: &Bits) -> Vec<Unit> {
    let units = accs.units(b);
    let last = units.len() - 1;
    let mut out = vec![];
    for (i, accs) in units.enumerate() {
        if i == last || accs.iter().any(|a| reach.touches(a)) {
            out.push(unit(accs, reach, starts));
        }
    }
    out
}

/// What the accesses `accs` of a statement or terminator do to the spilled locals.
fn unit(accs: &[Acc], reach: &mut Reach, starts: &Bits) -> Unit {
    let (u, n) = (reach.u, reach.u.len());
    #[cfg(test)]
    UNITS.with(|c| c.set(c.get() + 1));
    let mut unit = Unit {
        uses: Bits::new(n),
        kills: Bits::new(n),
        writes: Bits::new(n),
        addrs: Bits::new(n),
    };
    for a in accs {
        match a {
            Acc::Read(p) => reach.add(p.local.0 as usize, &mut unit.uses),
            Acc::Addr(p) => {
                reach.add(p.local.0 as usize, &mut unit.uses);
                if let Some(i) = u.index(p.local.0 as usize).filter(|_| !has_deref(p)) {
                    unit.addrs.set(i);
                }
            }
            Acc::Write(p) if has_deref(p) => reach.add(p.local.0 as usize, &mut unit.uses),
            Acc::Write(p) => {
                if let Some(i) = u.index(p.local.0 as usize) {
                    unit.writes.set(i);
                    if ends_value(p, starts) {
                        unit.kills.set(i);
                    }
                }
            }
        }
    }
    unit
}

/// Extended live-out set of every block over the CFG plus the suspension edges.
fn live_out(f: &Function, units: &[Vec<Unit>], extra: &[(usize, usize)], n: usize) -> Vec<Bits> {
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
    let mut queued = vec![true; nb];
    let mut work: std::collections::VecDeque<usize> =
        (components(&succs).into_iter()).flatten().collect();
    while let Some(b) = work.pop_front() {
        #[cfg(test)]
        LIVE_VISITS.with(|v| v.set(v.get() + 1));
        queued[b] = false;
        let mut o = Bits::new(n);
        for &s in &succs[b] {
            o.union(&live_in[s]);
        }
        // Through the block's units in place (`live_before` without a set per unit).
        let mut l = o.clone();
        for u in units[b].iter().rev() {
            l.minus(&u.kills);
            l.union(&u.uses);
        }
        out[b] = o;
        if l != live_in[b] {
            live_in[b] = l;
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

/// Maybe-written set at the start of every block (semantic CFG, seeded with the inputs).
fn written_in(f: &Function, accs: &Accesses, s: &Susp, u: &Universe) -> Vec<Bits> {
    let out = maybe_written(f, accs, s, u);
    let mut ins = vec![Bits::new(u.len()); f.blocks.len()];
    let inputs = u.project(&s.inputs);
    for &b in &s.starts {
        ins[b].union(&inputs);
    }
    for (from, to) in semantic_edges(f, &s.extra) {
        ins[to].union(&out[from]);
    }
    ins
}

/// The interference as defined before it was computed incrementally (tests compare the two):
/// the extended liveness swept over every block until nothing changes, and every pair of the
/// locals occupying their storage recorded at every unit.
#[cfg(test)]
pub(super) fn interference_reference(
    f: &Function,
    accs: &Accesses,
    pts: &[Set],
    spilled: &Bits,
    s: &Susp,
    starts: &Bits,
) -> Interference {
    let u = Universe::of_set(f.locals.len(), spilled);
    let n = u.len();
    let mut reach = Reach {
        pts,
        u: &u,
        memo: FxHashMap::default(),
    };
    let units: Vec<Vec<Unit>> = (0..f.blocks.len())
        .map(|b| {
            let units = accs.units(b);
            units.map(|a| unit(a, &mut reach, starts)).collect()
        })
        .collect();
    let nb = f.blocks.len();
    let mut succs: Vec<Vec<usize>> = (f.blocks.iter())
        .map(|blk| successors(&blk.term).iter().map(|s| s.0 as usize).collect())
        .collect();
    for &(from, to) in &s.extra {
        succs[from].push(to);
    }
    let mut live_in = vec![Bits::new(n); nb];
    let mut live_out = vec![Bits::new(n); nb];
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..nb).rev() {
            let mut o = Bits::new(n);
            for &s in &succs[b] {
                o.union(&live_in[s]);
            }
            let mut l = o.clone();
            for x in units[b].iter().rev() {
                l = x.live_before(&l);
            }
            live_out[b] = o;
            if l != live_in[b] {
                live_in[b] = l;
                changed = true;
            }
        }
    }
    let written_in = written_in(f, accs, s, &u);
    let mut interf = vec![Bits::new(n); n];
    for (b, us) in units.iter().enumerate() {
        let mut after = vec![Bits::new(n); us.len()];
        let mut live = live_out[b].clone();
        for (i, x) in us.iter().enumerate().rev() {
            after[i] = live.clone();
            live = x.live_before(&live);
        }
        let mut w = written_in[b].clone();
        for (x, after) in us.iter().zip(after) {
            let mut occ = x.live_before(&after);
            occ.union(&after);
            w.union(&x.writes);
            w.union(&x.addrs);
            occ.intersect(&w);
            occ.union(&x.writes);
            for y in occ.iter() {
                interf[y].union(&occ);
            }
        }
    }
    inputs_apart(&mut interf, &u, s);
    Interference { u, sets: interf }
}
