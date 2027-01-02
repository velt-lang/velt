//! State struct of a poll function, derived from the finished VIR function (dataflow in
//! flow.rs):
//!
//! 1. A local must survive suspension `k` if it is **live** at `k`'s resume or cancel block and
//!    **maybe written** before the block that suspended (set the tag to `k` and returned).
//!    Inputs (params/captures) are written by whoever built the state, so they survive when live
//!    at the start or at the cancel-before-start block.
//! 2. **Points-to**: a surviving pointer may point at a local that is not itself read after the
//!    suspension (`p = &x; await; *p`), so every local whose address may reach a spilled local
//!    is spilled too (pts.rs).
//! 3. **Layout**: `[result region @0] tag: u32, spilled locals…`; locals that are never needed
//!    at the same time share bytes (interference in overlap.rs, first-fit placement).
//! 4. **Rewrite**: every place rooted at a spilled local becomes `(*state).field…`, the
//!    placeholder state type is patched, and the remaining locals are renumbered.

mod flow;
mod overlap;
mod pts;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;

use rustc_hash::FxHashMap;

use flow::{Accesses, Bits, Susp, Universe};
use overlap::Interference;
use pts::Set;

use super::{CLOSE_BIT, DONE, DROP_BIT, PLACEHOLDER};
use crate::lower::{ice, Cx};
use crate::vir::{
    AggId, Const, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

/// Locals 0 and 1 are the poll function's params (`state`, `cx`).
const PARAMS: usize = 2;

/// Spill `f`'s suspension-crossing locals into a new state aggregate. Returns the aggregate
/// and the state field of every spilled (original) local. `starts`: the locals holding the
/// state of an awaited call, which the write of its tag starts anew (flow.rs `ends_value`).
pub(super) fn spill(
    cx: &mut Cx,
    f: &mut Function,
    result: Ty,
    name: &str,
    inputs: &[Local],
    starts: &[Local],
) -> (AggId, FxHashMap<Local, u32>) {
    let (spilled, interf) = analyse(f, inputs, starts);
    let (agg, fields) = layout(cx, f, &spilled, &interf, result, name);
    rewrite(f, agg, &fields);
    (agg, fields)
}

/// The state of a poll function whose body is thrown away (`Cx::sketches`): the result region, the
/// tag and the `inputs`, whose types are in `locals`. Which locals a suspension keeps is most of
/// the work of a poll function, and only the program's code depends on it.
pub(super) fn sketch(
    cx: &mut Cx,
    locals: &[Ty],
    result: Ty,
    name: &str,
    inputs: &[Local],
) -> (AggId, FxHashMap<Local, u32>) {
    let (size, align) = cx.size_align(result);
    let tag = u64::from(size.next_multiple_of(4));
    let (mut fields, mut map) = (vec![(Ty::U32, tag)], FxHashMap::default());
    let (mut end, mut align) = (tag + 4, align.max(4));
    for l in inputs {
        let ty = locals[l.0 as usize];
        let (s, a) = cx.size_align(ty);
        let at = end.next_multiple_of(u64::from(a));
        map.insert(*l, fields.len() as u32);
        fields.push((ty, at));
        (end, align) = (at + u64::from(s), align.max(a));
    }
    let size = end.next_multiple_of(u64::from(align));
    let l = cx.checked_layout(format!("{name} state"), size, align, fields);
    (cx.push_agg(l), map)
}

/// Steps 1 and 2 and the interference of step 3: the locals to spill, and which of them may
/// not share bytes.
fn analyse(f: &Function, inputs: &[Local], starts: &[Local]) -> (Bits, Interference) {
    let susp = suspension(f, inputs);
    let mut started = Bits::new(f.locals.len());
    for l in starts {
        started.set(l.0 as usize);
    }
    let accs = Accesses::of(f);
    let mut needed = suspended_locals(f, &accs, &susp, &started);
    let fresh = fresh_each_poll(f);
    needed.minus(&fresh);
    let pts = pts::points_to(f, &accs);
    let spilled = close_over_pointers(needed, &pts);
    let mut interf = overlap::interference(f, &accs, &pts, &spilled, &susp, &started);
    // One a spilled pointer may still reach keeps its field, which the dispatch block writes at
    // every resume, while any other spilled local may hold its value: it shares bytes with none.
    for l in fresh.iter().filter(|&l| spilled.get(l)) {
        interf.conflict_all(l);
    }
    (spilled, interf)
}

/// The locals the dispatch block (block 0) assigns: set anew at every poll, before the switch
/// to the resume point (a function's cached lookups, sync.rs `rw_reader`, rc.rs `lk_mode`), so
/// no value of theirs survives a suspension. The semantic CFG resumes past that block, where
/// they seem written before a suspension and read after it: spilled, their writes at every poll
/// would land on the bytes of locals held across the suspension, such as an awaited child's
/// state.
fn fresh_each_poll(f: &Function) -> Bits {
    let mut out = Bits::new(f.locals.len());
    for s in &f.blocks[0].stmts {
        if let Stmt::Assign(p, _) = s {
            let l = p.local.0 as usize;
            if p.proj.is_empty() && l >= PARAMS && l < f.locals.len() {
                out.set(l);
            }
        }
    }
    out
}

/// The suspension edges (suspending block → resume/cancel block) and start blocks of the
/// semantic CFG.
fn suspension(f: &Function, inputs: &[Local]) -> Susp {
    let Terminator::Switch { cases, .. } = &f.blocks[0].term else {
        ice("poll function without a dispatch switch")
    };
    let pend = suspending_blocks(f);
    let (mut extra, mut starts) = (vec![], vec![]);
    for &(tag, blk) in cases {
        let k = tag & !(DROP_BIT | CLOSE_BIT);
        let to = blk.0 as usize;
        if k == 0 {
            starts.push(to);
        } else if let Some(&from) = pend.get(&k) {
            extra.push((from, to));
        }
    }
    let inputs = inputs.iter().map(|l| l.0 as usize).collect();
    Susp {
        extra,
        starts,
        inputs,
    }
}

/// Locals whose value must survive some suspension (step 1 of the module docs). Liveness is
/// asked only at the resume/cancel and start blocks, and maybe-written only for the locals
/// live there.
fn suspended_locals(f: &Function, accs: &Accesses, s: &Susp, starts: &Bits) -> Bits {
    let n = f.locals.len();
    let query: Vec<usize> = s
        .extra
        .iter()
        .map(|e| e.1)
        .chain(s.starts.iter().copied())
        .collect();
    let live = flow::live_in_at(f, accs, &query, starts);
    let mut cands = Bits::new(n);
    for &b in &query {
        live[b].iter().for_each(|&l| cands.set(l));
    }
    let u = Universe::of_set(n, &cands);
    let written = flow::maybe_written(f, accs, s, &u);
    let mut ins = Bits::new(n);
    s.inputs.iter().for_each(|&l| ins.set(l));
    let mut out = Bits::new(n);
    for &(from, to) in &s.extra {
        for &l in &live[to] {
            if u.index(l).is_some_and(|i| written[from].get(i)) {
                out.set(l);
            }
        }
    }
    for &b in &s.starts {
        for &l in live[b].iter().filter(|&&l| ins.get(l)) {
            out.set(l);
        }
    }
    out
}

/// Block that suspends with tag `k` (its last statement stores `k` into the tag), per `k`.
fn suspending_blocks(f: &Function) -> FxHashMap<i128, usize> {
    let mut out = FxHashMap::default();
    for (b, blk) in f.blocks.iter().enumerate() {
        if !matches!(blk.term, Terminator::Return(_)) {
            continue;
        }
        if let Some(Stmt::Assign(p, Rvalue::Use(Operand::Const(Const::Int(k), _)))) =
            blk.stmts.last()
        {
            let is_tag = p.local == Local(0)
                && p.proj == [Proj::Deref(Ty::Agg(PLACEHOLDER)), Proj::Field(0)];
            if is_tag && k.get() != DONE && k.get() != super::generator::GEN_RUNNING {
                out.insert(k.get(), b);
            }
        }
    }
    out
}

/// The live set plus every local whose address may be held by a spilled local.
fn close_over_pointers(mut spilled: Bits, pts: &[Set]) -> Bits {
    let mut work: Vec<usize> = spilled.iter().collect();
    while let Some(x) = work.pop() {
        for y in pts[x].iter() {
            if y >= PARAMS && !spilled.get(y) {
                spilled.set(y);
                work.push(y);
            }
        }
    }
    spilled
}

/// `[result @0] tag: u32, spilled…`; returns the aggregate and local → field index. Spilled
/// locals are placed largest first at the lowest offset that does not overlap a local they
/// interfere with (overlap.rs), so locals of disjoint suspension points share bytes.
fn layout(
    cx: &mut Cx,
    f: &Function,
    spilled: &Bits,
    interf: &Interference,
    result: Ty,
    name: &str,
) -> (AggId, FxHashMap<Local, u32>) {
    let (rsize, ralign) = cx.size_align(result);
    let tag_off = u64::from(rsize.next_multiple_of(4));
    let mut fields = vec![(Ty::U32, tag_off)];
    let (base, mut align) = (tag_off + 4, ralign.max(4));
    let mut locals: Vec<(u32, u32, usize)> = spilled
        .iter()
        .filter(|&l| l >= PARAMS && l < f.locals.len())
        .map(|l| {
            let (s, a) = cx.size_align(f.locals[l].ty);
            (a, s, l)
        })
        .collect();
    locals.sort_by(|x, y| y.1.cmp(&x.1).then(y.0.cmp(&x.0)).then(x.2.cmp(&y.2)));
    let mut map = FxHashMap::default();
    // (local, offset, size) of the locals placed so far.
    let mut placed: Vec<(usize, u64, u64)> = vec![];
    let mut end = base;
    for (a, s, l) in locals {
        // The lowest offset past every placed local `l` interferes with that overlaps it. One
        // sweep over those in offset order finds it: a local starting past the offset ends the
        // sweep's bumps, and a bump never makes one before it overlap again. (Searching all
        // placed locals again after each bump cost locals² × bumps.)
        let s = u64::from(s);
        let busy: Vec<(u64, u64)> = (placed.iter())
            .filter(|&&(p, ..)| interf.conflict(l, p))
            .map(|&(_, o, os)| (o, os))
            .collect();
        let off = lowest_free(base, u64::from(a), s, busy);
        placed.push((l, off, s));
        end = end.max(off + s);
        align = align.max(a);
    }
    // Numbered in the order of the locals, not by place: code that names a field, this function's
    // or a caller's that fills in the inputs, stays the same when another local's size changes
    // (`velt dev` compares the code of a function that embeds another's state).
    placed.sort_unstable();
    for (l, off, _) in placed {
        map.insert(Local(l as u32), fields.len() as u32);
        fields.push((f.locals[l].ty, off));
    }
    let size = end.next_multiple_of(u64::from(align));
    let l = cx.checked_layout(format!("{name} state"), size, align, fields);
    let agg = cx.push_agg(l);
    (agg, map)
}

/// The lowest offset from `base`, a multiple of `align`, where `size` bytes overlap none of
/// `busy` (offset, size).
fn lowest_free(base: u64, align: u64, size: u64, mut busy: Vec<(u64, u64)>) -> u64 {
    busy.sort_unstable();
    let mut off = base.next_multiple_of(align);
    for (o, os) in busy {
        if off < o + os && o < off + size {
            off = (o + os).next_multiple_of(align);
        }
    }
    off
}

/// Move spilled locals into the state, patch the placeholder type, renumber the rest.
fn rewrite(f: &mut Function, agg: AggId, fields: &FxHashMap<Local, u32>) {
    let mut remap = vec![Local(0); f.locals.len()];
    let mut locals = vec![];
    for (i, l) in f.locals.iter().enumerate() {
        if !fields.contains_key(&Local(i as u32)) {
            remap[i] = Local(locals.len() as u32);
            locals.push(l.clone());
        }
    }
    places_mut(f, &mut |p: &mut Place| {
        for x in p.proj.iter_mut() {
            if *x == Proj::Deref(Ty::Agg(PLACEHOLDER)) {
                *x = Proj::Deref(Ty::Agg(agg));
            }
        }
        match fields.get(&p.local) {
            Some(&fi) => {
                let mut proj = vec![Proj::Deref(Ty::Agg(agg)), Proj::Field(fi)];
                proj.extend(std::mem::take(&mut p.proj).into_vec());
                *p = Place {
                    local: Local(0),
                    proj: proj.into(),
                };
            }
            None => p.local = remap[p.local.0 as usize],
        }
    });
    f.locals = locals;
}

fn operand_mut(o: &mut Operand, g: &mut impl FnMut(&mut Place)) {
    if let Operand::Copy(p) = o {
        g(p);
    }
}

/// Visit every place of a function mutably.
fn places_mut(f: &mut Function, g: &mut impl FnMut(&mut Place)) {
    for b in &mut f.blocks {
        for s in &mut b.stmts {
            match s {
                Stmt::Assign(p, rv) => {
                    g(p);
                    match rv {
                        Rvalue::Use(o) | Rvalue::Unary(_, o) | Rvalue::Cast(o, _) => {
                            operand_mut(o, g)
                        }
                        Rvalue::Binary(_, a, b) => {
                            operand_mut(a, g);
                            operand_mut(b, g);
                        }
                        Rvalue::AddrOf(p) => g(p),
                        Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                            ops.iter_mut().for_each(|o| operand_mut(o, g))
                        }
                    }
                }
                Stmt::MemCopy { dst, src, .. } => {
                    operand_mut(dst, g);
                    operand_mut(src, g);
                }
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    operand_mut(dst, g);
                    operand_mut(src, g);
                    operand_mut(len, g);
                }
                Stmt::MemSet { dst, byte, len } => {
                    operand_mut(dst, g);
                    operand_mut(byte, g);
                    operand_mut(len, g);
                }
                Stmt::Nop => {}
            }
        }
        match &mut b.term {
            Terminator::Branch { cond: o, .. }
            | Terminator::Switch { value: o, .. }
            | Terminator::Return(o) => operand_mut(o, g),
            Terminator::Call {
                callee, args, dest, ..
            } => {
                if let crate::vir::Callee::Ptr(through) = callee {
                    operand_mut(&mut through.target, g);
                }
                args.iter_mut().for_each(|a| operand_mut(a, g));
                if let Some(d) = dest {
                    g(d);
                }
            }
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}
