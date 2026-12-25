//! Which tracked slots each block's entry state holds: the live ones, read on some path before
//! they are assigned. A slot is mostly written and read within a few blocks, so the states
//! together are about as large as the function. With every slot in each they were the product of
//! its blocks and its slots: 10 GB for a `main` of 24,000 blocks (#5880).

use velt_vir::vir::{AggLayout, Function, Operand, Place, Rvalue, Stmt, Terminator};

use super::{addend, Addrs, Lat, Slots};
use crate::visit::{stmt_operands, successors, term_operands};
use crate::vtable_loads::slot_read;

/// What the slots hold while a block is walked. Those not live at its entry and not assigned in it
/// since hold what an earlier block left: they read as unknown.
pub(super) struct State {
    lat: Vec<Lat>,
    /// Per slot: the block visit that set it.
    set_at: Vec<u32>,
    visit: u32,
}

impl State {
    pub(super) fn new(slots: usize) -> State {
        State {
            lat: vec![Lat::Varies; slots],
            set_at: vec![0; slots],
            visit: 0,
        }
    }

    /// Starts a block whose `live` slots hold `entry`.
    pub(super) fn enter(&mut self, live: &[u32], entry: &[Lat]) {
        self.visit += 1;
        for (&slot, &lat) in live.iter().zip(entry) {
            self.set(slot as usize, lat);
        }
    }

    pub(super) fn get(&self, slot: usize) -> Lat {
        match self.set_at[slot] == self.visit {
            true => self.lat[slot],
            false => Lat::Varies,
        }
    }

    pub(super) fn set(&mut self, slot: usize, lat: Lat) {
        self.lat[slot] = lat;
        self.set_at[slot] = self.visit;
    }
}

/// The slots one statement or terminator reads (before it writes any) and writes.
#[derive(Default)]
struct Touched {
    reads: Vec<usize>,
    writes: Vec<usize>,
}

impl Addrs {
    /// Per block, the slots (of `n` tracked ones) live at its entry, in order.
    pub(super) fn live_in(&self, aggs: &[AggLayout], func: &Function, n: usize) -> Vec<Vec<u32>> {
        let blocks = func.blocks.len();
        let mut exposed: Vec<Vec<u32>> = vec![vec![]; n];
        let mut defs: Vec<Vec<u32>> = vec![vec![]; n];
        // Per slot: the last block that wrote it (`+ 1`), and the last it is exposed in.
        let (mut wrote, mut noted) = (vec![0; n], vec![0; n]);
        let mut preds: Vec<Vec<u32>> = vec![vec![]; blocks];
        let mut t = Touched::default();
        for (b, block) in func.blocks.iter().enumerate() {
            let at = b as u32 + 1;
            for i in 0..=block.stmts.len() {
                t.reads.clear();
                t.writes.clear();
                match block.stmts.get(i) {
                    Some(s) => self.touched_by(aggs, s, &mut t),
                    None => self.touched_by_term(aggs, &block.term, &mut t),
                }
                for &s in &t.reads {
                    if wrote[s] != at && std::mem::replace(&mut noted[s], at) != at {
                        exposed[s].push(b as u32);
                    }
                }
                for &s in &t.writes {
                    if std::mem::replace(&mut wrote[s], at) != at {
                        defs[s].push(b as u32);
                    }
                }
            }
            for next in successors(&block.term) {
                preds[next.0 as usize].push(b as u32);
            }
        }
        // Backwards from each block that reads the slot first, up to those that write it.
        let mut live: Vec<Vec<u32>> = vec![vec![]; blocks];
        let (mut writes, mut seen) = (vec![0; blocks], vec![0; blocks]);
        for (slot, mut stack) in exposed.into_iter().enumerate() {
            let mark = slot as u32 + 1;
            for &b in &defs[slot] {
                writes[b as usize] = mark;
            }
            for &b in &stack {
                seen[b as usize] = mark;
                live[b as usize].push(slot as u32);
            }
            while let Some(b) = stack.pop() {
                for &p in &preds[b as usize] {
                    let at = p as usize;
                    if writes[at] != mark && std::mem::replace(&mut seen[at], mark) != mark {
                        live[at].push(slot as u32);
                        stack.push(p);
                    }
                }
            }
        }
        live
    }

    /// The slots `step` reads and writes for `s`, and those a fold may read in it.
    fn touched_by(&self, aggs: &[AggLayout], s: &Stmt, t: &mut Touched) {
        stmt_operands(s, &mut |op| self.fold_read(aggs, op, t));
        let Stmt::Assign(d, rv) = s else { return };
        let read = |op: &Operand, t: &mut Touched| {
            if let Operand::Copy(p) = op {
                t.reads.extend(self.slot(p).and_then(|i| self.tracked[i]));
            }
        };
        if let Some(i) = self.slot(d) {
            if let Some(to) = self.tracked[i] {
                if let Some(op) = addend(rv) {
                    read(op, t);
                }
                t.writes.push(to);
            }
            return;
        }
        if let Some((i, len)) = self.whole_agg(d) {
            match rv {
                Rvalue::Aggregate(_, ops) if ops.len() == len => {
                    for (to, op) in self.tracked[i..i + len].iter().zip(ops) {
                        if to.is_some() {
                            read(op, t);
                        }
                    }
                }
                Rvalue::Use(Operand::Copy(src)) => {
                    if let Some(j) = self.same_shape(src, len) {
                        t.reads.extend(self.tracked[j..j + len].iter().flatten());
                    }
                }
                _ => {}
            }
        }
        self.writes_of(d, t);
    }

    fn touched_by_term(&self, aggs: &[AggLayout], term: &Terminator, t: &mut Touched) {
        term_operands(term, &mut |op| self.fold_read(aggs, op, t));
        if let Terminator::Call { dest: Some(d), .. } = term {
            self.writes_of(d, t);
        }
    }

    fn fold_read(&self, aggs: &[AggLayout], op: &Operand, t: &mut Touched) {
        if let Operand::Copy(p) = op {
            if let Some(Some(Slots::Ptr(i))) = self.slots.get(p.local.0 as usize) {
                if slot_read(aggs, 0, p).is_some() {
                    t.reads.extend(self.tracked[*i]);
                }
            }
        }
    }

    /// Every slot of the local `d` is in.
    fn writes_of(&self, d: &Place, t: &mut Touched) {
        t.writes
            .extend(self.tracked[self.range(d.local)].iter().flatten());
    }
}
