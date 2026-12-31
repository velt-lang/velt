//! Where a local is live: as one hull of points ([`Scan::ranges`]), and as the places where its
//! lifetime begins and ends on each path ([`Scan::lifetimes`]).

use super::{Cfg, Kind, Scan};

/// The most blocks one local's liveness walk visits. A local live in more (all over a long
/// loop) shares with none, so the work stays linear in the function's length.
pub const WALK_BUDGET: u32 = 1024;

/// Per block marks of one local, stamped with its number (no clearing between locals).
struct Marks {
    live_in: Vec<u32>,
    live_out: Vec<u32>,
    init_in: Vec<u32>,
    touched: Vec<u32>,
    /// Written whole in the block.
    kills: Vec<u32>,
    /// Written whole by its call, if that returns.
    returned: Vec<u32>,
    work: Vec<u32>,
    /// The blocks the local is live into.
    live_blocks: Vec<u32>,
    visits: u64,
}

impl Marks {
    fn new(blocks: usize) -> Marks {
        let none = || vec![u32::MAX; blocks];
        Marks {
            live_in: none(),
            live_out: none(),
            init_in: none(),
            touched: none(),
            kills: none(),
            returned: none(),
            work: Vec::new(),
            live_blocks: Vec::new(),
            visits: 0,
        }
    }

    /// Does the local `stamp` hold a value at the start of block `b` that is read later?
    fn holds_into(&self, b: u32, stamp: u32) -> bool {
        self.live_in[b as usize] == stamp && self.init_in[b as usize] == stamp
    }

    /// At its end?
    fn holds_out_of(&self, b: u32, stamp: u32) -> bool {
        let b = b as usize;
        self.live_out[b] == stamp && (self.init_in[b] == stamp || self.touched[b] == stamp)
    }
}

/// Where lifetimes begin and end in a block, by the number of the statement (the terminator's is the
/// number of statements).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lifetimes {
    /// The locals whose lifetime ends as the block is entered: it went on in a block before, for
    /// another way out of that.
    pub over: Vec<u32>,
    /// `(statement, local)`: it begins before that statement, sorted.
    pub begin: Vec<(u32, u32)>,
    /// `(statement, local)`: it ends after that statement, which is never the terminator, sorted.
    pub end: Vec<(u32, u32)>,
}

impl Scan {
    /// Marks where the local `stamp` is live. `false`: the walk was too long.
    fn walk(&self, stamp: u32, m: &mut Marks) -> bool {
        let Cfg {
            succs,
            preds,
            num,
            reached_from,
            pads,
            ..
        } = &self.cfg;
        let acc = &self.accesses[stamp as usize];
        // Upward-exposed reads (a read before any whole write in its block) and kills.
        m.work.clear();
        m.live_blocks.clear();
        // A block can have been written in (entered after an access) only if some access
        // block reaches it: `reached_from[b] >= first`.
        let first = acc.iter().map(|a| num[a.0 as usize]).min().unwrap_or(0);
        let mut prev_block = u32::MAX;
        let mut killed = false;
        for &(b, _, kind) in acc {
            if b != prev_block {
                prev_block = b;
                killed = false;
                m.touched[b as usize] = stamp;
            }
            match kind {
                Kind::Read
                    if !killed
                        && m.live_in[b as usize] != stamp
                        && reached_from[b as usize] >= first =>
                {
                    m.live_in[b as usize] = stamp;
                    m.live_blocks.push(b);
                    m.work.push(b);
                }
                Kind::Full => {
                    killed = true;
                    m.kills[b as usize] = stamp;
                }
                Kind::Returned => {
                    killed = true;
                    m.returned[b as usize] = stamp;
                }
                _ => {}
            }
        }
        // Backward liveness from the upward-exposed reads.
        let mut budget = WALK_BUDGET;
        while let Some(b) = m.work.pop() {
            m.visits += 1;
            budget -= 1;
            if budget == 0 {
                return false;
            }
            for &p in &preds[b as usize] {
                m.live_out[p as usize] = stamp;
                // (The way to a landing pad: the call wrote nothing.)
                let returns = pads[p as usize] != Some(b);
                if m.kills[p as usize] != stamp
                    && !(returns && m.returned[p as usize] == stamp)
                    && m.live_in[p as usize] != stamp
                    && reached_from[p as usize] >= first
                {
                    m.live_in[p as usize] = stamp;
                    m.live_blocks.push(p);
                    m.work.push(p);
                }
            }
        }
        // "Maybe written" within the live blocks: forward from the accessing blocks.
        for &(b, _, _) in acc {
            if m.work.last() != Some(&b) {
                m.work.push(b);
            }
        }
        while let Some(b) = m.work.pop() {
            m.visits += 1;
            for &s in &succs[b as usize] {
                if m.live_in[s as usize] == stamp && m.init_in[s as usize] != stamp {
                    m.init_in[s as usize] = stamp;
                    m.work.push(s);
                }
            }
        }
        true
    }

    /// Per local: the hull (first, last point) of where it is accessed or live, or `None`
    /// when it is never accessed. Also the number of block visits the walks made.
    pub fn ranges(&self) -> (Vec<Option<(u32, u32)>>, u64) {
        let mut m = Marks::new(self.bounds.len());
        let mut ranges = vec![None; self.accesses.len()];
        for (local, acc) in self.accesses.iter().enumerate() {
            let (Some(lo), Some(hi)) =
                (acc.iter().map(|a| a.1).min(), acc.iter().map(|a| a.1).max())
            else {
                continue;
            };
            let stamp = local as u32;
            if !self.walk(stamp, &mut m) {
                // Too long a walk (a value used all over a long loop): the whole function is
                // a range that holds, and leaves the local a slot of its own.
                ranges[local] = Some((0, u32::MAX));
                continue;
            }
            let (mut lo, mut hi) = (lo, hi);
            for &b in &m.live_blocks {
                if m.holds_into(b, stamp) {
                    lo = lo.min(self.bounds[b as usize].0);
                }
                // Live out and written: the block's end. A block is live-out only as a
                // predecessor of a live-in block, so look at those.
                for &p in &self.cfg.preds[b as usize] {
                    if m.holds_out_of(p, stamp) {
                        hi = hi.max(self.bounds[p as usize].1);
                    }
                }
            }
            ranges[local] = Some((lo, hi));
        }
        (ranges, m.visits)
    }

    /// Is the address of the shared local `local` taken?
    pub fn addressed(&self, local: usize) -> bool {
        self.accesses[local].iter().any(|a| a.2 == Kind::Addr)
    }

    /// Per block: where the lifetimes of the shared locals `of` begin and end. Each access of a local
    /// is between a begin and the next end on every path, and so is each way from a write to a read
    /// of it. An escaped local has none and lives all along, as one whose walk is too long, or that is read
    /// in the first block with what a loop around it wrote.
    pub fn lifetimes(&self, of: &[bool]) -> Vec<Lifetimes> {
        let mut m = Marks::new(self.bounds.len());
        let mut out = vec![Lifetimes::default(); self.bounds.len()];
        for (local, acc) in self.accesses.iter().enumerate() {
            let stamp = local as u32;
            if acc.is_empty() || !of[local] || self.escaped[local] || !self.walk(stamp, &mut m) {
                continue;
            }
            // Nothing comes before the first block, where a loop may lead back to it.
            if m.holds_into(0, stamp) {
                continue;
            }
            for of_block in acc.chunk_by(|a, b| a.0 == b.0) {
                let (b, first, _) = of_block[0];
                let last = of_block[of_block.len() - 1].1;
                let (start, end) = self.bounds[b as usize];
                // (The points of a block: its start, one for each statement, the terminator, its end.)
                if !m.holds_into(b, stamp) {
                    out[b as usize].begin.push((first - start - 1, stamp));
                }
                if m.holds_out_of(b, stamp) {
                    continue;
                }
                match last + 1 == end {
                    true => self.ends_after(b, stamp, &m, &mut out),
                    false => out[b as usize].end.push((last - start - 1, stamp)),
                }
            }
            // A way from a block it was not written on the way to, into one it is live in for another
            // way: it begins as the first one is left. (On the other ways out of that it stays begun,
            // which costs a place shared, no more.)
            for &b in &m.live_blocks {
                for &p in &self.cfg.preds[b as usize] {
                    if m.holds_out_of(p, stamp) {
                        self.ends_after(p, stamp, &m, &mut out);
                    } else if m.holds_into(b, stamp) {
                        let (start, end) = self.bounds[p as usize];
                        out[p as usize].begin.push((end - start - 2, stamp));
                    }
                }
            }
        }
        for l in &mut out {
            for places in [&mut l.begin, &mut l.end] {
                places.sort_unstable();
                places.dedup();
            }
            l.over.sort_unstable();
            l.over.dedup();
        }
        out
    }

    /// The lifetime of `local` ends on the ways out of block `b` to where it holds no value that is
    /// read.
    fn ends_after(&self, b: u32, local: u32, m: &Marks, out: &mut [Lifetimes]) {
        for &s in &self.cfg.succs[b as usize] {
            if !m.holds_into(s, local) {
                out[s as usize].over.push(local);
            }
        }
    }
}
