//! Locals that share a `cranelift_frontend::Variable`.
//!
//! `FunctionBuilder` keeps a table per variable, up to the last block that names it. A function with an
//! arm for each of thousands of types (what std's hooks do with an `any`) has thousands of variables, each
//! named in the few blocks of its arm, and thousands of blocks: over 100 MB for one function, while the
//! others are compiled beside it. In such a function the locals of one type whose blocks lie apart share a
//! variable, so the tables are about as many as the locals of one arm.
//!
//! A read must find the last write of its own local, so no write of another may lie on a way between the
//! two. A local's *span* is the blocks, by number, from the first to the last that names it, and the
//! spans of those that share don't meet. The local is alive in every block on a way from a write to a
//! read of it: one that is alive in a block outside its span (over a jump back, say) keeps a variable of
//! its own.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use cranelift_codegen::ir;
use rustc_hash::FxHashMap;
use velt_vir::vir::{self, Callee, Operand, Rvalue, Stmt, Terminator};

use crate::abi::scalar_type;

/// The entries in all tables from which sharing is worth a look at the function: 1 MB.
const LARGE: usize = 1 << 18;

/// The longest span, in blocks, of a local that shares: longer ones are few, and to follow each through
/// the whole function would take the square of its length.
const LONGEST: u32 = 256;

/// Per local, the one whose variable it takes, itself or one before it, for a function whose tables
/// would be large. `shares(i)`: local `i` becomes a variable that nothing else needs to know.
pub(super) fn plan(function: &vir::Function, shares: impl Fn(usize) -> bool) -> Option<Vec<u32>> {
    let large = |variables: usize| variables.saturating_mul(function.blocks.len()) >= LARGE;
    if !large(function.locals.len()) {
        return None;
    }
    let shares: Vec<bool> = (0..function.locals.len()).map(shares).collect();
    large(shares.iter().filter(|s| **s).count()).then(|| assign(function, &shares))
}

pub(super) fn assign(function: &vir::Function, shares: &[bool]) -> Vec<u32> {
    let named = named(function, shares);
    let before = before(function);
    let mut seen = vec![u32::MAX; function.blocks.len()];
    let mut spans: Vec<(u32, u32, u32)> = vec![];
    for (i, blocks) in (0..).zip(&named) {
        if let (Some(first), Some(last)) = (blocks.first(), blocks.last()) {
            let span = (first.block, last.block);
            if span.1 - span.0 < LONGEST && stays(function, i, blocks, span, &before, &mut seen) {
                spans.push((span.0, span.1, i));
            }
        }
    }
    spans.sort_unstable();
    let mut to: Vec<u32> = (0..function.locals.len() as u32).collect();
    // Per type: the variables, by the end of the last span each has.
    let mut used: FxHashMap<ir::Type, BinaryHeap<Reverse<(u32, u32)>>> = FxHashMap::default();
    for (first, last, i) in spans {
        let ty = scalar_type(function.locals[i as usize].ty);
        let used = used.entry(ty).or_default();
        if let Some(&Reverse((end, of))) = used.peek() {
            if end < first {
                used.pop();
                to[i as usize] = of;
            }
        }
        used.push(Reverse((last, to[i as usize])));
    }
    // Of those that share the lowest has the variable: it is the first to get its storage.
    let mut lowest: Vec<u32> = (0..to.len() as u32).collect();
    for (i, &of) in (0..).zip(&to) {
        let low = &mut lowest[of as usize];
        *low = i.min(*low);
    }
    to.iter().map(|&of| lowest[of as usize]).collect()
}

/// What a block does with a local it names.
#[derive(Clone, Copy)]
struct Named {
    block: u32,
    /// It reads what a block before it wrote.
    reads: bool,
    /// It writes the local before its terminator.
    writes: bool,
}

/// Per local that `shares`, the blocks that name it, in order. A parameter is written before block 0,
/// which nothing here says: it shares with none.
fn named(function: &vir::Function, shares: &[bool]) -> Vec<Vec<Named>> {
    let mut named: Vec<Vec<Named>> = vec![vec![]; function.locals.len()];
    let params = function.params.len();
    let mut name = |block: u32, local: vir::Local, write: Option<bool>| {
        let i = local.0 as usize;
        if i < params || !shares[i] {
            return;
        }
        if named[i].last().is_none_or(|n| n.block != block) {
            named[i].push(Named {
                block,
                reads: write.is_none(),
                writes: false,
            });
        }
        if let Some(n) = named[i].last_mut() {
            n.writes |= write == Some(true);
        }
    };
    for (b, block) in (0..).zip(&function.blocks) {
        for s in &block.stmts {
            reads_of(s, &mut |l| name(b, l, None));
            if let Stmt::Assign(dest, _) = s {
                // Through a pointer it reads the pointer.
                name(b, dest.local, dest.proj.is_empty().then_some(true));
            }
        }
        reads_at_end(&block.term, &mut |l| name(b, l, None));
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            name(b, d.local, d.proj.is_empty().then_some(false));
        }
    }
    named
}

fn reads_of(s: &Stmt, read: &mut dyn FnMut(vir::Local)) {
    let mut op = |o: &Operand| {
        if let Operand::Copy(p) = o {
            read(p.local);
        }
    };
    match s {
        Stmt::Assign(_, rv) => match rv {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => op(a),
            Rvalue::Binary(_, a, b) => {
                op(a);
                op(b);
            }
            Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => ops.iter().for_each(op),
            Rvalue::AddrOf(p) => read(p.local),
        },
        Stmt::MemCopy { dst, src, .. } => {
            op(dst);
            op(src);
        }
        Stmt::MemCopyDyn { dst, src, len, .. } => {
            op(dst);
            op(src);
            op(len);
        }
        Stmt::MemSet { dst, byte, len } => {
            op(dst);
            op(byte);
            op(len);
        }
        Stmt::Nop => {}
    }
}

fn reads_at_end(end: &Terminator, read: &mut dyn FnMut(vir::Local)) {
    let mut op = |o: &Operand| {
        if let Operand::Copy(p) = o {
            read(p.local);
        }
    };
    match end {
        Terminator::Branch { cond: a, .. }
        | Terminator::Switch { value: a, .. }
        | Terminator::Return(a) => op(a),
        Terminator::Call { callee, args, .. } => {
            if let Callee::Ptr(through) = callee {
                op(&through.target);
            }
            args.iter().for_each(op);
        }
        Terminator::Goto(_) | Terminator::Unreachable => {}
    }
}

/// Whether local `i`, which `blocks` name, is alive in no block outside `span`: followed back from
/// its reads to the writes. `seen` holds, per block, the local last alive at its start.
fn stays(
    function: &vir::Function,
    i: u32,
    blocks: &[Named],
    span: (u32, u32),
    before: &[Vec<u32>],
    seen: &mut [u32],
) -> bool {
    let mut work = vec![];
    for n in blocks.iter().filter(|n| n.reads) {
        seen[n.block as usize] = i;
        work.push(n.block);
    }
    while let Some(b) = work.pop() {
        for &p in &before[b as usize] {
            if p < span.0 || p > span.1 {
                return false;
            }
            let at = blocks.binary_search_by_key(&p, |n| n.block);
            // A call that unwinds writes nothing.
            let result = match &function.blocks[p as usize].term {
                Terminator::Call {
                    dest: Some(d),
                    unwind,
                    ..
                } => d.local.0 == i && d.proj.is_empty() && unwind.is_none_or(|pad| pad.0 != b),
                _ => false,
            };
            let written = result || at.is_ok_and(|at| blocks[at].writes);
            if !written && seen[p as usize] != i {
                seen[p as usize] = i;
                work.push(p);
            }
        }
    }
    true
}

/// Per block, those that go to it.
fn before(function: &vir::Function) -> Vec<Vec<u32>> {
    let mut before = vec![vec![]; function.blocks.len()];
    for (from, block) in (0..).zip(&function.blocks) {
        let mut to = |b: &vir::BlockId| before[b.0 as usize].push(from);
        match &block.term {
            Terminator::Goto(b) => to(b),
            Terminator::Branch { then, els, .. } => {
                to(then);
                to(els);
            }
            Terminator::Switch { cases, default, .. } => {
                cases.iter().for_each(|(_, b)| to(b));
                to(default);
            }
            Terminator::Call { next, unwind, .. } => {
                to(next);
                unwind.iter().for_each(to);
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }
    before
}
