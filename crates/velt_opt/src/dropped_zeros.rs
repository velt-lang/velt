//! The zeroing a string's drop leaves in a local that no path reads again goes (#4099).
//!
//! Lowering drops a string (velt_vir `lower/strings.rs` `str_drop`) by calling the runtime for a
//! heap string, which gives up its count and zeroes it, and by zeroing the three words of any
//! other in place: `l.0 = 0; l.1 = 0; l.2 = 0`. The zero makes the local the empty string, so a
//! later read or a second drop (a cleanup pad, a loop's next drop) sees nothing to own. Where the
//! local dies there, the stores are dead, but LLVM keeps them: the local's address goes to
//! `velt_rt_str_drop` on the heap path, so its slot is memory. In a loop that makes a short-lived
//! string (`const s = \`${v}\`` and a read of `s.length`), that is three stores and a jump an
//! iteration: `bench/stdport/int_to_string` ran about 5% of its instructions there.
//!
//! A store `l.k = 0` of a string local `l` goes when, from right after it, no path reaches a use
//! of `l` before an assignment of the whole of `l`:
//! - a use is a read of `l` or of a part of it, `&l` taken, or any use of a pointer that may point
//!   to `l` ([`Flows::pointers`]: `&l` and its copies, casts and offsets, and addresses derived
//!   from those, `&(*p).f`), including handing one to a call (a second drop), writing through
//!   one, or a call writing its result into a part of `l` or through such a pointer;
//! - the paths go through every successor and end at a return. A call whose result is the whole
//!   of `l` assigns it on its normal edge only: its unwind pad runs without that write (vir.rs
//!   invariant 14), so a read there is a use.
//!
//! One backward liveness pass decides every store of the function (bit sets of the candidate
//! locals per block, iterated to a fixed point, [`CHUNK`] candidates at a time), so the cost is
//! the blocks times the candidates over 64, not a walk to the function's end from every drop.
//!
//! A local whose address may be kept somewhere the analysis does not see keeps its stores, as do
//! parameters:
//! - its address stored but in a whole local whose address is not taken (in a field, through a
//!   pointer, in an address-taken local), or put in an aggregate's or intrinsic's operand;
//! - a pointer to it handed to a call that returns a pointer, through a function pointer, or to
//!   any callee not known to keep none of its arguments
//!   ([`Runtime::keeps_no_argument`](crate::borrowed_copies::Runtime::keeps_no_argument)).
//!
//! So a read after the drop, which would see the zero, stays impossible: there is none to see it.

use velt_vir::vir::{Function, Local, Operand, Proj, Rvalue, Stmt, Terminator, Ty, STR_AGG};

use crate::borrowed_copies::Runtime;
use crate::locals::{place_ty, Usage};
use crate::visit::{stmt_operands, successors, term_operands};

/// The candidates one liveness pass tracks: its bit sets are `CHUNK / 64` words a block.
const CHUNK: usize = 4096;

/// Remove the dead zero stores of `func`'s string locals; returns whether any went.
pub(crate) fn run(rt: &Runtime, func: &mut Function) -> bool {
    let dead = dead_stores(rt, func).0;
    if dead.is_empty() {
        return false;
    }
    for (b, si) in dead {
        func.blocks[b].stmts[si] = Stmt::Nop;
    }
    true
}

/// The zero stores of `func` no path reads (block, statement), and how many block transfers the
/// liveness passes evaluated (the tests bound it).
fn dead_stores(rt: &Runtime, func: &Function) -> (Vec<(usize, usize)>, usize) {
    // Most functions zero no string local: nothing else to do for them.
    let mut zeroed: Vec<Local> = (func.blocks.iter().flat_map(|b| &b.stmts))
        .filter_map(|s| zero_store(func, s))
        .collect();
    if zeroed.is_empty() {
        return (vec![], 0);
    }
    zeroed.sort_unstable_by_key(|l| l.0);
    zeroed.dedup();
    let flows = Flows::of(rt, func, &Usage::of(func));
    let n = func.locals.len();
    let (mut dead, mut transfers) = (vec![], 0);
    // Per local, the last candidate whose pointers took it (`Flows::pointers`).
    let mut stamp = vec![0u32; n];
    let mut mark = 0u32;
    // Per local: its index among this chunk's candidates, and the candidates it may point to.
    let mut idx: Vec<u32> = vec![u32::MAX; n];
    let mut ptr_to: Vec<Vec<u32>> = vec![vec![]; n];
    let mut cands: Vec<Local> = vec![];
    let cfg = Cfg::of(func);
    let mut pending = zeroed.into_iter();
    loop {
        cands.clear();
        for l in pending.by_ref() {
            mark += 1;
            let Some(ptrs) = flows.pointers(l, &mut stamp, mark) else {
                continue;
            };
            let c = cands.len() as u32;
            idx[l.0 as usize] = c;
            for q in ptrs {
                ptr_to[q.0 as usize].push(c);
            }
            cands.push(l);
            if cands.len() == CHUNK {
                break;
            }
        }
        if cands.is_empty() {
            break;
        }
        let words = cands.len().div_ceil(64);
        let live = Live {
            func,
            cfg: &cfg,
            idx: &idx,
            ptr_to: &ptr_to,
            words,
        };
        transfers += live.decide(&mut dead);
        for &l in &cands {
            idx[l.0 as usize] = u32::MAX;
        }
        ptr_to.iter_mut().for_each(Vec::clear);
    }
    (dead, transfers)
}

/// The string local `l` when `s` is `l.k = 0`: a word of a local that is not a parameter.
fn zero_store(func: &Function, s: &Stmt) -> Option<Local> {
    let Stmt::Assign(dest, Rvalue::Use(Operand::Const(c, Ty::U64))) = s else {
        return None;
    };
    if !matches!(c, velt_vir::vir::Const::Int(0)) || dest.proj.len() != 1 {
        return None;
    }
    if !matches!(dest.proj[0], Proj::Field(_)) {
        return None;
    }
    let l = dest.local;
    let is_param = (l.0 as usize) < func.params.len();
    let is_string = func.locals.get(l.0 as usize).map(|d| d.ty) == Some(Ty::Agg(STR_AGG));
    (!is_param && is_string).then_some(l)
}

/// Where addresses flow in a function, found in one walk: per local, the whole locals assigned
/// its address, and those assigned a copy, cast or offset of its value or an address derived from
/// it (`&(*q).f`); and which addresses and values go somewhere else.
struct Flows {
    /// Per local: the whole locals assigned `&l` (or `&l.…`).
    addr: Vec<Vec<Local>>,
    /// Per local: the whole locals assigned a copy, cast or offset of its value, or an address
    /// derived from it.
    copies: Vec<Vec<Local>>,
    /// Per local: its address goes somewhere else.
    addr_escapes: Vec<bool>,
    /// Per local: its value goes somewhere else.
    value_escapes: Vec<bool>,
}

impl Flows {
    fn of(rt: &Runtime, func: &Function, usage: &Usage) -> Flows {
        let n = func.locals.len();
        let mut f = Flows {
            addr: vec![vec![]; n],
            copies: vec![vec![]; n],
            addr_escapes: vec![false; n],
            value_escapes: vec![false; n],
        };
        let taken = |q: Local| (usage.locals.get(q.0 as usize)).is_some_and(|u| u.address_taken);
        let local = |op: &Operand| match op {
            Operand::Copy(q) if q.proj.is_empty() => Some(q.local),
            _ => None,
        };
        for block in &func.blocks {
            for s in &block.stmts {
                let Stmt::Assign(dest, rv) = s else {
                    continue;
                };
                let whole = dest.proj.is_empty() && !taken(dest.local);
                let flow = |f: &mut Flows, q: Local| match whole {
                    true => f.copies[q.0 as usize].push(dest.local),
                    false => f.value_escapes[q.0 as usize] = true,
                };
                match rv {
                    // `&(*q).f`: an address derived from `q`'s value, not one of `q` itself.
                    Rvalue::AddrOf(q) if q.proj.iter().any(|p| matches!(p, Proj::Deref(_))) => {
                        flow(&mut f, q.local);
                    }
                    Rvalue::AddrOf(q) => match whole {
                        true => f.addr[q.local.0 as usize].push(dest.local),
                        false => f.addr_escapes[q.local.0 as usize] = true,
                    },
                    Rvalue::Use(op) | Rvalue::Cast(op, _) | Rvalue::Unary(_, op) => {
                        if let Some(q) = local(op) {
                            flow(&mut f, q);
                        }
                    }
                    Rvalue::Binary(_, x, y) => {
                        for q in [local(x), local(y)].into_iter().flatten() {
                            flow(&mut f, q);
                        }
                    }
                    Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                        for q in ops.iter().filter_map(local) {
                            f.value_escapes[q.0 as usize] = true;
                        }
                    }
                }
            }
            if let Terminator::Call {
                callee, args, dest, ..
            } = &block.term
            {
                let ty = dest.as_ref().map(|d| place_ty(&[], func, d));
                let hands_back = matches!(ty, Some(Some(Ty::Ptr) | None));
                if hands_back || !rt.keeps_no_argument(callee, dest.is_some()) {
                    for q in args.iter().filter_map(local) {
                        f.value_escapes[q.0 as usize] = true;
                    }
                }
            }
        }
        f
    }

    /// The locals that may hold a pointer to `l`: `&l` (or a part of it) and the copies, casts,
    /// offsets and derived addresses of such a pointer. `None` when the address may be kept
    /// somewhere else. `stamp` marks the locals taken with `mark`, which no other call uses.
    fn pointers(&self, l: Local, stamp: &mut [u32], mark: u32) -> Option<Vec<Local>> {
        if self.addr_escapes[l.0 as usize] {
            return None;
        }
        let mut out = vec![];
        let mut work: Vec<Local> = self.addr[l.0 as usize].clone();
        while let Some(q) = work.pop() {
            if std::mem::replace(&mut stamp[q.0 as usize], mark) == mark {
                continue;
            }
            if self.value_escapes[q.0 as usize] {
                return None;
            }
            out.push(q);
            work.extend(self.copies[q.0 as usize].iter().copied());
        }
        Some(out)
    }
}

/// One chunk's liveness: candidate `idx[l]` is live at a point when a path from there uses `l`
/// before assigning the whole of it.
struct Live<'a> {
    func: &'a Function,
    cfg: &'a Cfg,
    /// Per local: its index among the chunk's candidates, or `u32::MAX`.
    idx: &'a [u32],
    /// Per local: the candidates it may point to.
    ptr_to: &'a [Vec<u32>],
    /// The words of a set.
    words: usize,
}

impl Live<'_> {
    /// Iterates the blocks' live-in sets to a fixed point, then records the dead zero stores.
    /// Returns the block transfers the iteration evaluated.
    fn decide(&self, dead: &mut Vec<(usize, usize)>) -> usize {
        let nb = self.func.blocks.len();
        let w = self.words;
        let mut live_in = vec![0u64; nb * w];
        let mut cur = vec![0u64; w];
        // A worklist in postorder: a block's predecessors go back on it when its set grows. It
        // starts with the blocks that name a candidate or a pointer to one: any other block's set
        // stays empty until a successor's grows, so a chunk costs the blocks where its
        // candidates live, not every block.
        let mut queued: Vec<bool> = (0..nb).map(|b| self.mentions(b)).collect();
        let mut work: std::collections::VecDeque<usize> = (self.cfg.order.iter().copied())
            .filter(|&b| queued[b])
            .collect();
        let mut transfers = 0;
        while let Some(b) = work.pop_front() {
            queued[b] = false;
            transfers += 1;
            self.transfer(b, &live_in, &mut cur, None);
            let slot = &mut live_in[b * w..(b + 1) * w];
            if slot != cur.as_slice() {
                slot.copy_from_slice(&cur);
                for &p in &self.cfg.preds[b] {
                    if !std::mem::replace(&mut queued[p], true) {
                        work.push_back(p);
                    }
                }
            }
        }
        for b in (0..nb).filter(|&b| self.cfg.zeroes[b]) {
            self.transfer(b, &live_in, &mut cur, Some(dead));
        }
        transfers
    }

    /// Does block `b` name one of the chunk's candidates, or a local that may point to one?
    fn mentions(&self, b: usize) -> bool {
        let ours =
            |l: Local| self.idx[l.0 as usize] != u32::MAX || !self.ptr_to[l.0 as usize].is_empty();
        let block = &self.func.blocks[b];
        let mut read = false;
        let mut named = false;
        let mut op = |o: &Operand| read |= matches!(o, Operand::Copy(p) if ours(p.local));
        for s in &block.stmts {
            stmt_operands(s, &mut op);
            if let Stmt::Assign(dest, rv) = s {
                named |= ours(dest.local) || matches!(rv, Rvalue::AddrOf(p) if ours(p.local));
            }
        }
        term_operands(&block.term, &mut op);
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            named |= ours(d.local);
        }
        read || named
    }

    /// `cur` = the live set at the start of block `b`, from its successors' `live_in`; with
    /// `dead`, records the zero stores of candidates not live right after them.
    fn transfer(
        &self,
        b: usize,
        live_in: &[u64],
        cur: &mut [u64],
        mut dead: Option<&mut Vec<(usize, usize)>>,
    ) {
        let w = self.words;
        let block = &self.func.blocks[b];
        let succ = |n: usize| &live_in[n * w..(n + 1) * w];
        cur.fill(0);
        match &block.term {
            Terminator::Call {
                dest, next, unwind, ..
            } => {
                cur.copy_from_slice(succ(next.0 as usize));
                // The whole of a candidate assigned by the call: on its normal edge only.
                if let Some(d) = dest.as_ref().filter(|d| d.proj.is_empty()) {
                    self.clear(cur, d.local);
                }
                if let Some(u) = unwind {
                    union(cur, succ(u.0 as usize));
                }
                if let Some(d) = dest {
                    // A part of a candidate written, or anything written through a pointer.
                    if !d.proj.is_empty() {
                        self.set(cur, d.local);
                    }
                    self.set_pointees(cur, d.local);
                }
            }
            _ => {
                for &n in &self.cfg.succs[b] {
                    union(cur, succ(n));
                }
            }
        }
        term_operands(&block.term, &mut |op| self.read(cur, op));
        for (si, s) in block.stmts.iter().enumerate().rev() {
            if let Some(dead) = dead.as_deref_mut() {
                if let Some(l) = zero_store(self.func, s) {
                    let c = self.idx[l.0 as usize];
                    if c != u32::MAX && cur[c as usize / 64] & (1 << (c % 64)) == 0 {
                        dead.push((b, si));
                    }
                }
            }
            self.step(cur, s);
        }
    }

    /// The live set before statement `s`, from the one after it.
    fn step(&self, cur: &mut [u64], s: &Stmt) {
        if let Stmt::Assign(dest, rv) = s {
            if dest.proj.is_empty() {
                self.clear(cur, dest.local);
            } else {
                // A write through a pointer to a candidate (a store of a part of the candidate
                // itself uses nothing).
                self.set_pointees(cur, dest.local);
            }
            if let Rvalue::AddrOf(p) = rv {
                self.set(cur, p.local);
            }
        }
        stmt_operands(s, &mut |op| self.read(cur, op));
    }

    fn read(&self, cur: &mut [u64], op: &Operand) {
        if let Operand::Copy(p) = op {
            self.set(cur, p.local);
            self.set_pointees(cur, p.local);
        }
    }

    fn set(&self, cur: &mut [u64], l: Local) {
        let c = self.idx[l.0 as usize];
        if c != u32::MAX {
            cur[c as usize / 64] |= 1 << (c % 64);
        }
    }

    fn set_pointees(&self, cur: &mut [u64], q: Local) {
        for &c in &self.ptr_to[q.0 as usize] {
            cur[c as usize / 64] |= 1 << (c % 64);
        }
    }

    fn clear(&self, cur: &mut [u64], l: Local) {
        let c = self.idx[l.0 as usize];
        if c != u32::MAX {
            cur[c as usize / 64] &= !(1 << (c % 64));
        }
    }
}

fn union(cur: &mut [u64], other: &[u64]) {
    cur.iter_mut().zip(other).for_each(|(c, o)| *c |= o);
}

/// The function's blocks: their successors and predecessors, the order the liveness visits them
/// in, and which hold a zero store.
struct Cfg {
    succs: Vec<Vec<usize>>,
    preds: Vec<Vec<usize>>,
    order: Vec<usize>,
    zeroes: Vec<bool>,
}

impl Cfg {
    fn of(func: &Function) -> Cfg {
        let succs: Vec<Vec<usize>> = (func.blocks.iter())
            .map(|b| {
                successors(&b.term)
                    .into_iter()
                    .map(|n| n.0 as usize)
                    .collect()
            })
            .collect();
        let mut preds = vec![vec![]; succs.len()];
        for (b, ns) in succs.iter().enumerate() {
            for &n in ns {
                preds[n].push(b);
            }
        }
        let order = postorder(&succs);
        let zeroes = (func.blocks.iter())
            .map(|b| b.stmts.iter().any(|s| zero_store(func, s).is_some()))
            .collect();
        Cfg {
            succs,
            preds,
            order,
            zeroes,
        }
    }
}

/// Every block in postorder of a depth-first walk from the entry (then from each block it does
/// not reach): a backward pass that visits them in this order sees most successors first.
fn postorder(succs: &[Vec<usize>]) -> Vec<usize> {
    let nb = succs.len();
    let mut seen = vec![false; nb];
    let mut order = Vec::with_capacity(nb);
    let mut stack: Vec<(usize, usize)> = vec![];
    for root in 0..nb {
        if std::mem::replace(&mut seen[root], true) {
            continue;
        }
        stack.push((root, 0));
        while let Some((b, k)) = stack.last_mut() {
            let b = *b;
            match succs[b].get(*k) {
                Some(&n) => {
                    *k += 1;
                    if !std::mem::replace(&mut seen[n], true) {
                        stack.push((n, 0));
                    }
                }
                None => {
                    order.push(b);
                    stack.pop();
                }
            }
        }
    }
    order
}

#[cfg(test)]
#[path = "dropped_zeros_tests.rs"]
mod tests;
