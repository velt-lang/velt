//! The interference of overlap.rs as it is defined, a whole set for each fact of each statement: what
//! the tests compare it with.

use super::flow::{ends_value, has_deref, Acc, Accesses, Bits, Susp, Universe};
use super::overlap::{inputs_apart, written_in, Interference};
use super::pts::{reach, Set};
use crate::lower::successors;
use crate::vir::Function;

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
    fn live_before(&self, after: &Bits) -> Bits {
        let mut l = after.clone();
        l.minus(&self.kills);
        l.union(&self.uses);
        l
    }
}

/// `reach(q)` restricted to the universe.
struct Reach<'a> {
    pts: &'a [Set],
    u: &'a Universe,
}

impl Reach<'_> {
    /// `into |= reach(q) ∩ universe`.
    fn add(&self, q: usize, into: &mut Bits) {
        let all = reach(self.pts, q);
        (all.iter().filter_map(|y| self.u.index(y))).for_each(|i| into.set(i));
    }
}

/// What the accesses `accs` of a statement or terminator do to the spilled locals.
fn unit(accs: &[Acc], reach: &Reach, starts: &Bits) -> Unit {
    let (u, n) = (reach.u, reach.u.len());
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

/// The interference as defined before it was computed incrementally (tests compare the two):
/// the extended liveness swept over every block until nothing changes, and every pair of the
/// locals occupying their storage recorded at every unit.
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
    let reach = Reach { pts, u: &u };
    let units: Vec<Vec<Unit>> = (0..f.blocks.len())
        .map(|b| {
            let units = accs.units(b);
            units.map(|a| unit(a, &reach, starts)).collect()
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
    let (written_in, _) = written_in(f, accs, s, &u);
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
