//! Where the slots of a function's locals start and end ([`Lives::spans`]), as LLVM wants to be told.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Kind, Lives, Walk};

/// The locals whose slot starts, and those whose slot ends, before a statement: by block and
/// statement, where the number of statements stands for the terminator. At one place the ends come
/// first.
#[derive(Default, Debug, PartialEq)]
pub struct Spans {
    /// Those that start before the first block, which something jumps back to.
    pub entry: Vec<u32>,
    pub starts: FxHashMap<(u32, u32), Vec<u32>>,
    pub ends: FxHashMap<(u32, u32), Vec<u32>>,
}

impl Lives {
    /// The spans of the locals asked about but the escaped ones and those a walk gave up on.
    ///
    /// A slot starts where an access finds it not started, and ends after the last access whose value
    /// or write is wanted: after a statement, or at the start of each block that follows. Where only
    /// one of the ways into a block brings a value that is wanted there, the slot starts at the end of
    /// the others: what reads it may be guarded by a flag, and a slot has to have started on every way
    /// to an access. Taking the address is no access here: the slot has its place all along.
    pub fn spans(&self) -> Spans {
        let mut out = Spans::default();
        let mut walk = Walk::new(self);
        for local in 0..self.accesses.len() {
            if !self.asked[local]
                || self.escaped[local]
                || !self.accesses[local].iter().any(|a| a.2 != Kind::Addr)
            {
                continue;
            }
            if walk.local(local as u32) {
                self.span(&walk, local as u32, &mut out);
            }
        }
        out
    }

    /// The statement at point `p` of block `b`.
    fn statement(&self, b: u32, p: u32) -> u32 {
        p - self.bounds[b as usize].0 - 1
    }

    /// The terminator of block `b`, as a statement.
    fn terminator(&self, b: u32) -> u32 {
        self.statement(b, self.bounds[b as usize].1 - 1)
    }

    fn span(&self, walk: &Walk, local: u32, out: &mut Spans) {
        let (succs, preds) = (&self.cfg.succs, &self.cfg.preds);
        let mut starts: Vec<(u32, u32)> = vec![];
        let mut ends: Vec<(u32, u32)> = vec![];
        // The blocks it is alive at the end of.
        let mut open: Vec<u32> = vec![];
        let acc: Vec<&(u32, u32, Kind)> = (self.accesses[local as usize].iter())
            .filter(|a| a.2 != Kind::Addr)
            .collect();
        for in_block in acc.chunk_by(|x, y| x.0 == y.0) {
            let b = in_block[0].0;
            let mut started = walk.alive_in(b);
            let mut rest = in_block;
            for here in in_block.chunk_by(|x, y| x.1 == y.1) {
                rest = &rest[here.len()..];
                let s = self.statement(b, here[0].1);
                if !started {
                    starts.push((b, s));
                    started = true;
                }
                // What comes next that says whether the value is wanted.
                let wanted = match rest.iter().find(|a| a.2 != Kind::Partial) {
                    Some(next) => next.2 == Kind::Read,
                    None => walk.alive_out(b),
                };
                if wanted {
                    continue;
                }
                started = false;
                match s == self.terminator(b) {
                    true => ends.extend(succs[b as usize].iter().map(|&n| (n, 0))),
                    false => ends.push((b, s + 1)),
                }
            }
            if started {
                open.push(b);
            }
        }
        // Blocks it is alive all through.
        let accessed: FxHashSet<u32> = acc.iter().map(|a| a.0).collect();
        for &b in &walk.live_blocks {
            if walk.alive_in(b) && !accessed.contains(&b) && walk.alive_out(b) {
                open.push(b);
            }
        }
        open.sort_unstable();
        // The ways in that bring nothing; the function's own entry is one.
        if walk.alive_in(0) {
            out.entry.push(local);
        }
        let mut late: Vec<u32> = vec![];
        for &b in walk.live_blocks.iter().filter(|&&b| walk.alive_in(b)) {
            for &p in &preds[b as usize] {
                if open.binary_search(&p).is_err() {
                    late.push(p);
                }
            }
        }
        late.sort_unstable();
        late.dedup();
        for &p in &late {
            starts.push((p, self.terminator(p)));
        }
        // The ways out where nothing wants it.
        for &b in open.iter().chain(&late) {
            for &n in &succs[b as usize] {
                if !walk.alive_in(n) {
                    ends.push((n, 0));
                }
            }
        }
        ends.sort_unstable();
        ends.dedup();
        for at in starts {
            out.starts.entry(at).or_default().push(local);
        }
        for at in ends {
            out.ends.entry(at).or_default().push(local);
        }
    }
}
