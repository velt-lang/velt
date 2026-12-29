//! Dataflow over a finished poll function (all on VIR locals):
//! - backward **liveness**: reads, address-taking and writes through a pointer use a local; a
//!   whole-local write kills it; a partial (field) write is neither;
//! - forward **maybe-written**: has any write/address-of of the local happened on some path —
//!   over the *semantic* CFG, where a resume/cancel block is entered from the block that
//!   suspended (set the tag, returned 0), not from the dispatch block.
//!
//! Both are per-local problems (a local's facts never depend on another local's), so they are
//! computed only where and for whom they are asked: liveness per local by walking back from
//! its uses (cost: the size of its live range), maybe-written over a [`Universe`] of the
//! locals in question. A large function with one `await` costs time linear in its size, not
//! blocks × locals.

pub(super) use crate::lower::bits::Bits;
#[cfg(test)]
pub(super) use crate::lower::bits::WORDS;
use crate::lower::successors;
use crate::vir::{Function, Operand, Place, Proj, Rvalue, Stmt, Terminator};

/// A subset of the locals, numbered densely in ascending local order, so a [`Bits`] per block
/// over it costs the subset's size rather than the function's local count.
pub(super) struct Universe {
    /// Per local: its index in the universe, or `u32::MAX`.
    idx: Vec<u32>,
    /// Per index: the local.
    members: Vec<usize>,
}

impl Universe {
    /// The universe of `set` (over `n` locals).
    pub(super) fn of_set(n: usize, set: &Bits) -> Self {
        let mut idx = vec![u32::MAX; n];
        let members: Vec<usize> = set.iter().filter(|&l| l < n).collect();
        for (i, &l) in members.iter().enumerate() {
            idx[l] = i as u32;
        }
        Universe { idx, members }
    }
    pub(super) fn len(&self) -> usize {
        self.members.len()
    }
    /// Index of local `l`, if it is a member.
    pub(super) fn index(&self, l: usize) -> Option<usize> {
        self.idx
            .get(l)
            .and_then(|&i| (i != u32::MAX).then_some(i as usize))
    }
    /// `locals` (local indexes) as a set over the universe.
    pub(super) fn project(&self, locals: &[usize]) -> Bits {
        let mut out = Bits::new(self.len());
        for &l in locals {
            if let Some(i) = self.index(l) {
                out.set(i);
            }
        }
        out
    }
}

/// The suspension structure of a poll function: `extra` edges of the semantic CFG
/// (suspending block → resume/cancel block), and the start blocks entered with the `inputs`
/// (params/captures, written by whoever built the state).
pub(super) struct Susp {
    pub(super) extra: Vec<(usize, usize)>,
    pub(super) starts: Vec<usize>,
    pub(super) inputs: Vec<usize>,
}

/// One access of a local by a statement or terminator, in evaluation order.
pub(super) enum Acc<'a> {
    Read(&'a Place),
    Addr(&'a Place),
    Write(&'a Place),
}

fn operand_acc<'a>(o: &'a Operand, out: &mut Vec<Acc<'a>>) {
    if let Operand::Copy(p) = o {
        out.push(Acc::Read(p));
    }
}

pub(super) fn stmt_acc<'a>(s: &'a Stmt, out: &mut Vec<Acc<'a>>) {
    match s {
        Stmt::Assign(p, rv) => {
            match rv {
                Rvalue::Use(o) | Rvalue::Unary(_, o) | Rvalue::Cast(o, _) => operand_acc(o, out),
                Rvalue::Binary(_, a, b) => {
                    operand_acc(a, out);
                    operand_acc(b, out);
                }
                Rvalue::AddrOf(p) => out.push(Acc::Addr(p)),
                Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                    ops.iter().for_each(|o| operand_acc(o, out))
                }
            }
            out.push(Acc::Write(p));
        }
        Stmt::MemCopy { dst, src, .. } => {
            operand_acc(dst, out);
            operand_acc(src, out);
        }
        Stmt::MemCopyDyn { dst, src, len, .. } => {
            operand_acc(dst, out);
            operand_acc(src, out);
            operand_acc(len, out);
        }
        Stmt::MemSet { dst, byte, len } => {
            operand_acc(dst, out);
            operand_acc(byte, out);
            operand_acc(len, out);
        }
        Stmt::Nop => {}
    }
}

pub(super) fn term_acc<'a>(t: &'a Terminator, out: &mut Vec<Acc<'a>>) {
    match t {
        Terminator::Branch { cond: o, .. }
        | Terminator::Switch { value: o, .. }
        | Terminator::Return(o) => operand_acc(o, out),
        Terminator::Call {
            callee, args, dest, ..
        } => {
            if let crate::vir::Callee::Ptr(through) = callee {
                operand_acc(&through.target, out);
            }
            args.iter().for_each(|a| operand_acc(a, out));
            if let Some(d) = dest {
                out.push(Acc::Write(d));
            }
        }
        Terminator::Goto(_) | Terminator::Unreachable => {}
    }
}

/// The accesses of a whole function, collected once for the analyses that each go through them.
pub(super) struct Accesses<'a> {
    all: Vec<Acc<'a>>,
    /// Where each unit's begin in `all`: a block's statements in order, then its terminator; and
    /// the end.
    units: Vec<usize>,
    /// Where each block's units begin in `units`, and the end.
    blocks: Vec<usize>,
}

impl<'a> Accesses<'a> {
    pub(super) fn of(f: &'a Function) -> Self {
        let units: usize = f.blocks.iter().map(|b| b.stmts.len() + 1).sum();
        let mut out = Accesses {
            all: Vec::with_capacity(2 * units),
            units: Vec::with_capacity(units + 1),
            blocks: Vec::with_capacity(f.blocks.len() + 1),
        };
        for b in &f.blocks {
            out.blocks.push(out.units.len());
            for s in &b.stmts {
                out.units.push(out.all.len());
                stmt_acc(s, &mut out.all);
            }
            out.units.push(out.all.len());
            term_acc(&b.term, &mut out.all);
        }
        out.blocks.push(out.units.len());
        out.units.push(out.all.len());
        out
    }

    /// Those of block `b`, in order.
    fn block(&self, b: usize) -> &[Acc<'a>] {
        &self.all[self.units[self.blocks[b]]..self.units[self.blocks[b + 1]]]
    }

    /// Those of block `b`, of each statement and then of the terminator.
    pub(super) fn units(&self, b: usize) -> impl ExactSizeIterator<Item = &[Acc<'a>]> {
        (self.blocks[b]..self.blocks[b + 1]).map(|u| &self.all[self.units[u]..self.units[u + 1]])
    }
}

pub(super) fn has_deref(p: &Place) -> bool {
    p.proj.iter().any(|x| matches!(x, Proj::Deref(_)))
}

/// Does a direct write to `p` (no dereference) end its local's old value? A write of the whole
/// local does; so does the write of the tag of an awaited call's state (`starts`, the locals
/// suspend.rs `await_child` makes): ctor.rs `init_state` writes the tag first, which starts the
/// state anew, and the call reads only what `init_state` writes after it. Without that, an
/// awaited state in a loop would stay live around the back edge and share bytes with no other
/// awaited state of the loop.
pub(super) fn ends_value(p: &Place, starts: &Bits) -> bool {
    p.proj.is_empty()
        || (matches!(p.proj.as_slice(), [Proj::Field(0)]) && starts.get(p.local.0 as usize))
}

/// Live-in locals (ascending) of every block in `query`; other blocks get an empty list.
///
/// A local is live into block `b` if some path from `b`'s start reaches a use of it without
/// first passing a whole write ([`ends_value`]). Each local is traced back from the blocks that use
/// it before any whole write in them, through predecessors, stopping at blocks that kill it.
pub(super) fn live_in_at(
    f: &Function,
    accs: &Accesses,
    query: &[usize],
    starts: &Bits,
) -> Vec<Vec<usize>> {
    let (n, nb) = (f.locals.len(), f.blocks.len());
    // Per local: blocks with an upward-exposed use, and blocks that kill it.
    let mut gens: Vec<Vec<u32>> = vec![vec![]; n];
    let mut kills: Vec<Vec<u32>> = vec![vec![]; n];
    // `killed[l] == b + 1`: local `l` was killed earlier in block `b` (same for `genned`).
    let (mut killed, mut genned) = (vec![0u32; n], vec![0u32; n]);
    for b in 0..nb {
        let mark = b as u32 + 1;
        for acc in accs.block(b) {
            let (p, uses, kill) = match *acc {
                Acc::Read(p) | Acc::Addr(p) => (p, true, false),
                Acc::Write(p) if has_deref(p) => (p, true, false),
                Acc::Write(p) => (p, false, ends_value(p, starts)),
            };
            let l = p.local.0 as usize;
            if kill {
                if killed[l] != mark {
                    killed[l] = mark;
                    kills[l].push(b as u32);
                }
            } else if uses && killed[l] != mark && genned[l] != mark {
                genned[l] = mark;
                gens[l].push(b as u32);
            }
        }
    }
    let mut preds: Vec<Vec<u32>> = vec![vec![]; nb];
    for (b, blk) in f.blocks.iter().enumerate() {
        for s in successors(&blk.term) {
            preds[s.0 as usize].push(b as u32);
        }
    }
    let mut is_query = vec![false; nb];
    for &q in query {
        is_query[q] = true;
    }
    let mut out = vec![vec![]; nb];
    // `seen[b] == l + 1`: `l` is known live into `b` (same for `kill_mark`).
    let (mut seen, mut kill_mark) = (vec![0u32; nb], vec![0u32; nb]);
    let mut work = vec![];
    for l in 0..n {
        let mark = l as u32 + 1;
        for &b in &kills[l] {
            kill_mark[b as usize] = mark;
        }
        for &b in &gens[l] {
            if seen[b as usize] != mark {
                seen[b as usize] = mark;
                work.push(b as usize);
            }
        }
        while let Some(b) = work.pop() {
            if is_query[b] {
                out[b].push(l);
            }
            for &p in &preds[b] {
                let p = p as usize;
                if seen[p] != mark && kill_mark[p] != mark {
                    seen[p] = mark;
                    work.push(p);
                }
            }
        }
    }
    out
}

/// Maybe-written set (over universe `u`) at the end of every block over the semantic CFG:
/// ordinary edges except those leaving the dispatch block 0, plus the suspension edges; the
/// start blocks are entered with the inputs written.
pub(super) fn maybe_written(f: &Function, accs: &Accesses, s: &Susp, u: &Universe) -> Vec<Bits> {
    let nb = f.blocks.len();
    let mut out = vec![Bits::new(u.len()); nb];
    for (b, w) in out.iter_mut().enumerate() {
        for acc in accs.block(b) {
            if let Acc::Write(p) | Acc::Addr(p) = *acc {
                if let Some(i) = u.index(p.local.0 as usize).filter(|_| !has_deref(p)) {
                    w.set(i);
                }
            }
        }
    }
    let ins = u.project(&s.inputs);
    for &b in &s.starts {
        out[b].union(&ins);
    }
    let (mut succs, mut preds) = (vec![vec![]; nb], vec![vec![]; nb]);
    for (from, to) in semantic_edges(f, &s.extra) {
        succs[from].push(to);
        preds[to].push(from);
    }
    // The set at the end of a block is the writes of every block reaching it. So over the
    // strongly connected components, sources first, a component's set is its blocks' writes
    // plus the sets of the components entering it, each computed once. (A fixpoint over the
    // edges took a round per edge against the block order, each round the whole function.)
    let comps = components(&succs);
    let mut comp_of = vec![0; nb];
    for (c, bs) in comps.iter().enumerate() {
        bs.iter().for_each(|&b| comp_of[b] = c);
    }
    for (c, bs) in comps.iter().enumerate().rev() {
        // Most components are one block, whose own set grows; it is cloned only for the others.
        let Some((&last, rest)) = bs.split_last() else {
            continue;
        };
        let mut acc = std::mem::take(&mut out[last]);
        rest.iter().for_each(|&b| _ = acc.union(&out[b]));
        for &b in bs {
            for &p in preds[b].iter().filter(|&&p| comp_of[p] != c) {
                acc.union(&out[p]);
            }
        }
        for &b in rest {
            out[b].assign(&acc);
        }
        out[last] = acc;
    }
    out
}

/// The strongly connected components of the graph `succs` (Tarjan), each listed after every
/// component it reaches.
pub(super) fn components(succs: &[Vec<usize>]) -> Vec<Vec<usize>> {
    const NONE: usize = usize::MAX;
    let n = succs.len();
    let (mut index, mut low, mut on_stack) = (vec![NONE; n], vec![0; n], vec![false; n]);
    let (mut stack, mut comps, mut next) = (vec![], vec![], 0);
    macro_rules! enter {
        ($v:expr) => {{
            let v = $v;
            index[v] = next;
            low[v] = next;
            next += 1;
            stack.push(v);
            on_stack[v] = true;
        }};
    }
    for root in 0..n {
        if index[root] != NONE {
            continue;
        }
        enter!(root);
        // The depth-first path: each block with the index of its next successor.
        let mut path = vec![(root, 0)];
        while let Some(top) = path.last_mut() {
            let (v, i) = *top;
            if let Some(&w) = succs[v].get(i) {
                top.1 += 1;
                if index[w] == NONE {
                    enter!(w);
                    path.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            path.pop();
            if let Some(&(p, _)) = path.last() {
                low[p] = low[p].min(low[v]);
            }
            if low[v] == index[v] {
                let mut comp = vec![];
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                comps.push(comp);
            }
        }
    }
    comps
}

/// Edges of the semantic CFG: ordinary edges except those leaving the dispatch block 0, plus
/// `extra` (suspending block → resume/cancel block).
pub(super) fn semantic_edges(f: &Function, extra: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut edges: Vec<(usize, usize)> = extra.to_vec();
    for (b, blk) in f.blocks.iter().enumerate().skip(1) {
        edges.extend(successors(&blk.term).iter().map(|s| (b, s.0 as usize)));
    }
    edges
}
