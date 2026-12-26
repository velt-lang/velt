//! Range checks that a dominating check already proves, decided at compile time.
//!
//! A check `at > len - 2` before a vector load, or `i < len` before an element access, is
//! redundant when an earlier branch established `base + K <= len` and `at` is `base` plus at most
//! `K - 2`: the pattern of a structure that checks a node's whole range once and then reads
//! words at constant offsets in it (a B-tree in one arena, bbtree's nodes read through raw
//! pointers in Rust). LLVM cannot prove it: Velt's integer arithmetic wraps, so `base + 6` is
//! not known to be at most `base + 128` without knowing that neither wraps.
//!
//! An abstract interpretation over the CFG of the unsigned integer locals:
//! - **Values:** a local is `b + k` for an offset `k` in `[lo, hi]` (equal modulo 2^64), where `b` is
//!   a local whose value is unknown, or is in `[lo, hi]` exactly (no base). A local that nothing
//!   is known about is itself plus 0.
//! - **Facts:** `x + K <= y`, mathematical (not modulo), for locals `x` (or 0) and `y`, from the
//!   edges of branches on comparisons, and copied along with a copy of either local.
//! - **Terms besides locals** (`transfer::Cx`): a frozen param's field, one value for the call; a
//!   array header's field read through a pointer local (`(*p as T[]).1`, or in an object that
//!   holds the array, `(*p as C).2.1`), the value in memory until a write
//!   that may reach it (a store through a pointer but an element's, one into a local that may
//!   hold a header, a `memset` or copy, a call, `p` assigned); the same field of a header held in
//!   a local (`xs.1`, an array the function made), until the local is written (or memory, when
//!   its address is taken). An append's call only grows a header's fields: what bounds one from
//!   below stays (an index checked against the length is still below it after a write
//!   elsewhere in the array appended), so a write at that index keeps no append path;
//!   and a signed local as `u64`, which `cast s as u64` reads and a copy `t = s` passes on, so
//!   a check of a copy of a checked index is decided (`big = sa <= sb ? ra : rb` after `ra` and
//!   `rb` were checked).
//! - **Kills:** assigning a local forgets its value, every value based on it and every fact naming
//!   it, so facts stay true although VIR locals are assigned more than once (loops).
//! - **Joins** keep what all predecessors agree on (a local that is one value on one path and
//!   another on the other keeps the facts both have), and widen the intervals at a loop's head
//!   reached repeatedly; a loop's own test then bounds its counter again on the edge into the body.
//!
//! **The no-wrap argument.** A proof that `b + hi <= y - d` with `x + K <= y` facts uses only
//! non-negative offsets, so every partial sum along the way was at most `y`, below 2^64: none of
//! the wrapping additions that computed the value wrapped, and the compared values are the
//! mathematical ones. A comparison so decided becomes a constant, and `simplify_cfg` drops the
//! dead panic path.

use velt_vir::vir::{
    AggLayout, BinOp, Const, Function, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::visit::successors;

mod addresses;
mod domain;
mod edges;
mod fields;
mod live;
mod order;
mod signed;
mod terms;
mod transfer;
mod whole;

use domain::{meet, unsigned, widen, State, WIDEN_AFTER};
use edges::{decide, edge_states};
use terms::{frozen_fields, header_locals, pointer_reads};
use transfer::{transfer_block, Cx};

/// Decide the comparisons of `func`'s branches that earlier checks prove; returns whether any
/// was decided.
pub(crate) fn run(aggs: &[AggLayout], func: &mut Function) -> bool {
    run_with(aggs, &[], func)
}

/// Whether `func` calls one of `appends` (by function index).
pub(crate) fn calls_append(appends: &[bool], func: &Function) -> bool {
    func.blocks.iter().any(|b| {
        matches!(&b.term, Terminator::Call { callee: velt_vir::vir::Callee::Func(f), .. }
            if appends.get(f.0 as usize) == Some(&true))
    })
}

/// [`run`], knowing which functions of the program are appends (`appends`, by index), whose
/// calls only grow array headers (`transfer::Cx::grow`).
pub(crate) fn run_with(aggs: &[AggLayout], appends: &[bool], func: &mut Function) -> bool {
    let n = func.blocks.len();
    if n == 0 {
        return false;
    }
    if !has_range_check(func) && !has_repeated_read_check(func) {
        return false;
    }
    let threaded = thread_bool_copies(func);
    let decisions = analyse(aggs, appends, func);
    let changed = threaded || !decisions.is_empty();
    for (bi, v) in decisions {
        if let Terminator::Branch { cond, .. } = &mut func.blocks[bi].term {
            *cond = Operand::Const(Const::Bool(v), Ty::Bool);
        }
    }
    changed
}

/// Whether `func` compares something with `y - k` for a constant `k`: the form of a range
/// check (`b > len - 8`, velt/simd's `at > length - 2`) from which the facts that decide other
/// checks come. Without one nothing can be decided, and the analysis is skipped.
fn has_range_check(func: &Function) -> bool {
    let mut subs: Vec<u32> = vec![];
    for b in &func.blocks {
        for s in &b.stmts {
            if let Stmt::Assign(pl, Rvalue::Binary(BinOp::Sub, _, Operand::Const(..))) = s {
                if pl.proj.is_empty() {
                    subs.push(pl.local.0);
                }
            }
        }
    }
    if subs.is_empty() {
        return false;
    }
    let is_sub = |op: &Operand| matches!(op, Operand::Copy(p) if p.proj.is_empty() && subs.contains(&p.local.0));
    func.blocks.iter().flat_map(|b| &b.stmts).any(|s| {
        matches!(s, Stmt::Assign(_, Rvalue::Binary(BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, a, b)) if is_sub(a) || is_sub(b))
    })
}

/// Whether `func` compares signed locals as `u64` with one field read through a pointer more than
/// once (`i32` indices checked against `(*p as T[]).1`): the shape of an array's checks one after
/// another, which a check earlier on every path may prove (`union(a, b)` checks `ra` and `rb`,
/// then the `big` and `small` that are each one of them). Unsigned ones don't count: the backend
/// finds the same comparison made twice. A field of a header held in a local counts too (an
/// array a function made, whose writes at the length append).
fn has_repeated_read_check(func: &Function) -> bool {
    let read_of = |rv: &Rvalue| match rv {
        Rvalue::Use(Operand::Copy(p)) if matches!(p.proj.first(), Some(Proj::Deref(_))) => {
            Some(p.clone())
        }
        Rvalue::Use(Operand::Copy(p))
            if matches!(p.proj.as_slice(), [Proj::Field(_)])
                && matches!(func.locals.get(p.local.0 as usize), Some(d) if matches!(d.ty, Ty::Agg(_))) =>
        {
            Some(p.clone())
        }
        _ => None,
    };
    let local = |op: &Operand| match op {
        Operand::Copy(p) if p.proj.is_empty() => Some(p.local.0 as usize),
        _ => None,
    };
    // Per local, a read through a pointer it is assigned (one, should there be several), and
    // whether it is a signed local as `u64`.
    let mut reads: Vec<Option<Place>> = vec![None; func.locals.len()];
    let mut signed = vec![false; func.locals.len()];
    let mut n = 0;
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        let Stmt::Assign(pl, rv) = s else { continue };
        if !pl.proj.is_empty() {
            continue;
        }
        let v = pl.local.0 as usize;
        match rv {
            Rvalue::Cast(op, Ty::U64) => {
                signed[v] |= local(op)
                    .is_some_and(|l| func.locals[l].ty.is_signed() || func.locals[l].ty == Ty::F64);
            }
            Rvalue::Use(op) => signed[v] |= local(op).is_some_and(|l| signed[l]),
            _ => {}
        }
        if let Some(p) = read_of(rv) {
            reads[v] = Some(p);
            n += 1;
        }
    }
    if n < 2 {
        return false;
    }
    let mut compared: Vec<&Place> = vec![];
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        let Stmt::Assign(_, Rvalue::Binary(BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, a, b)) =
            s
        else {
            continue;
        };
        for (op, index) in [(a, b), (b, a)] {
            if !local(index).is_some_and(|l| signed[l]) {
                continue;
            }
            let Operand::Copy(p) = op else { continue };
            let read = if p.proj.is_empty() {
                reads.get(p.local.0 as usize).and_then(Option::as_ref)
            } else {
                Some(p)
            };
            if let Some(r) = read {
                if compared.contains(&r) {
                    return true;
                }
                compared.push(r);
            }
        }
    }
    false
}

/// Thread branches on a bool that a predecessor just copied from another: `a || b` lowered as
/// `x = c1; branch c1 -> B / R; R: x = c2; goto B; B: branch x -> T / E` becomes `branch c1 ->
/// T / R; R: x = c2; branch c2 -> T / E`, so each comparison guards its own edges, the shape
/// the analysis reads facts from. `B` (no statements) is left for `simplify_cfg` to drop; `x`
/// keeps its assignments for any other use. Returns whether anything was threaded.
fn thread_bool_copies(func: &mut Function) -> bool {
    let mut changed = false;
    // A bool whose address is taken anywhere may change through the pointer: never threaded.
    let mut addressed = vec![false; func.locals.len()];
    for b in &func.blocks {
        for s in &b.stmts {
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                if let Some(a) = addressed.get_mut(p.local.0 as usize) {
                    *a = true;
                }
            }
        }
    }
    for bi in 0..func.blocks.len() {
        // The block `bi` jumps into, when it is an empty branch on a bool local.
        let targets = successors(&func.blocks[bi].term);
        for b in targets {
            let b = b.0 as usize;
            if b == bi || !func.blocks[b].stmts.is_empty() {
                continue;
            }
            let Terminator::Branch {
                cond: Operand::Copy(x),
                then,
                els,
            } = func.blocks[b].term.clone()
            else {
                continue;
            };
            if !x.proj.is_empty() || func.locals[x.local.0 as usize].ty != Ty::Bool {
                continue;
            }
            // The last assignment of `x` in `bi`, a copy of `y` that nothing after changes.
            let stmts = &func.blocks[bi].stmts;
            let Some(at) = stmts.iter().rposition(
                |s| matches!(s, Stmt::Assign(pl, _) if pl.local == x.local && pl.proj.is_empty()),
            ) else {
                continue;
            };
            let Stmt::Assign(_, Rvalue::Use(Operand::Copy(y))) = &stmts[at] else {
                continue;
            };
            if !y.proj.is_empty()
                || y.local == x.local
                || addressed[y.local.0 as usize]
                || addressed[x.local.0 as usize]
            {
                continue;
            }
            let y = y.local;
            let later_writes = stmts[at + 1..].iter().any(|s| {
                matches!(s, Stmt::Assign(pl, _) if pl.local == y || pl.local == x.local)
                    || matches!(s, Stmt::Assign(_, Rvalue::AddrOf(pl)) if pl.local == y || pl.local == x.local)
            });
            if later_writes {
                continue;
            }
            match func.blocks[bi].term.clone() {
                Terminator::Goto(t) if t.0 as usize == b => {
                    func.blocks[bi].term = Terminator::Branch {
                        cond: Operand::Copy(velt_vir::vir::Place::local(y)),
                        then,
                        els,
                    };
                    changed = true;
                }
                Terminator::Branch {
                    cond: Operand::Copy(c),
                    then: t1,
                    els: e1,
                } if c.proj.is_empty() && c.local == y => {
                    // On `bi`'s own edges `y` (so `x`) is known.
                    let t2 = if t1.0 as usize == b { then } else { t1 };
                    let e2 = if e1.0 as usize == b { els } else { e1 };
                    if t2 != t1 || e2 != e1 {
                        func.blocks[bi].term = Terminator::Branch {
                            cond: Operand::Copy(c),
                            then: t2,
                            els: e2,
                        };
                        changed = true;
                    }
                }
                _ => {}
            }
        }
    }
    changed
}

/// Most blocks times tracked locals the analysis takes on in any function, and most blocks
/// times tracked locals live at once (`live::Live::most`) in a larger one it takes on.
const MAX_WORK: usize = 50_000;

/// Most blocks times tracked locals the analysis takes on in a function that counts in whole
/// doubles and appends (`worth_a_large_walk`): what its transfers and joins cost grows with.
const MAX_TRACKED_WORK: usize = 200_000;

/// The branches whose comparison is decided, and to what.
fn analyse(aggs: &[AggLayout], appends: &[bool], func: &Function) -> Vec<(usize, bool)> {
    let n = func.blocks.len();
    let whole = whole::whole_locals(func);
    let tracked = tracked_locals(func, &whole);
    // Each visit meets states of up to one value per tracked local live there (`live::prune`),
    // and its statements cost in proportion to the tracked locals: past these sizes the analysis
    // costs more compile time than its decisions are worth. The cheap tests first: liveness of a
    // function too large anyway is not computed.
    let count = tracked.iter().filter(|t| **t).count();
    if n * count > MAX_WORK {
        if n * count > MAX_TRACKED_WORK || !worth_a_large_walk(appends, func, &whole, &tracked) {
            return vec![];
        }
        let rpo = rpo_rank(func);
        let live = live::live_in(func, &tracked, &rpo);
        if n * live.most() > MAX_WORK {
            return vec![];
        }
        return walk(aggs, appends, func, whole, tracked, &live, &rpo);
    }
    let rpo = rpo_rank(func);
    let live = live::live_in(func, &tracked, &rpo);
    walk(aggs, appends, func, whole, tracked, &live, &rpo)
}

/// Whether a function past `MAX_WORK` blocks times tracked locals is worth its analysis: one
/// that counts in whole doubles (`whole`) and appends, the push and copy loops whose writes the
/// facts of whole counters decide (permutations' `fannkuch`, after inlining). In a large function
/// without both, a std routine of a program (a map's resize, a sort's merge), the facts found
/// cost more compile time than the checks they decide are worth.
fn worth_a_large_walk(appends: &[bool], func: &Function, whole: &[bool], tracked: &[bool]) -> bool {
    whole.iter().zip(tracked).any(|(w, t)| *w && *t) && calls_append(appends, func)
}

/// The analysis of `func` over its CFG to a fixpoint, then the branches it decides.
fn walk(
    aggs: &[AggLayout],
    appends: &[bool],
    func: &Function,
    whole: Vec<bool>,
    tracked: Vec<bool>,
    live: &live::Live,
    rpo: &[usize],
) -> Vec<(usize, bool)> {
    let n = func.blocks.len();
    let frozen = frozen_fields(aggs, func);
    let array = (aggs.iter().position(|a| a.name == velt_vir::ARRAY_AGG_NAME))
        .map(|a| velt_vir::vir::AggId(a as u32));
    let elem = match array {
        Some(array) => crate::invariant_reads::elements::element_pointers(aggs, func, array),
        None => vec![],
    };
    let reads = pointer_reads(aggs, func, array, &elem, &frozen);
    let mut through = vec![false; func.locals.len()];
    for (p, _) in &reads {
        through[*p as usize] = true;
    }
    let (addr_of, escaped) = addresses::local_addresses(func, appends);
    let cx = Cx {
        func,
        frozen,
        reads,
        through,
        elem,
        headers: header_locals(aggs, func),
        tracked: tracked.clone(),
        appends,
        addr_of,
        escaped,
        built: terms::constant_aggregates(func),
        whole,
    };
    let mut ins: Vec<Option<State>> = vec![None; n];
    let mut arrivals = vec![0u32; n];
    // Per block, the state along each edge into it last walked (`((predecessor, edge), state)`,
    // `edge` the edge's position among the predecessor's successors: a branch whose two targets
    // are one block reaches it twice, once with each truth of its condition, and the block's
    // state is their join); the entry is reached from outside too.
    let mut arrived: Vec<Vec<((usize, usize), State)>> = vec![vec![]; n];
    arrived[0].push(((usize::MAX, 0), State::default()));
    // Per block, the edges into it: a block with one has its state from that edge alone, with no
    // join to keep the edge's state for.
    let mut edges_in = vec![0u32; n];
    edges_in[0] = 1;
    for b in &func.blocks {
        for s in successors(&b.term) {
            if let Some(e) = edges_in.get_mut(s.0 as usize) {
                *e += 1;
            }
        }
    }
    ins[0] = Some(State::default());
    // Blocks in a reverse postorder with each loop before what follows it (`order`), the earliest
    // pending one first: a block's predecessors outside loops are done before it, so most blocks
    // are visited once or twice.
    let (rank, heads) = order::visit_order(func, rpo);
    let mut work = std::collections::BTreeSet::new();
    work.insert((rank[0], 0usize));
    let mut budget = n * 16;
    while let Some((_, bi)) = work.pop_first() {
        if budget == 0 {
            return vec![];
        }
        budget -= 1;
        let Some(state) = ins[bi].clone() else {
            continue;
        };
        let out = transfer_block(&cx, &tracked, bi, state);
        for (succ, slot, mut edge) in edge_states(&cx, &tracked, bi, out) {
            // Pruned before the join: the meets then run on what can still be read in `succ`.
            live::prune(&cx, &mut edge, live, succ);
            // The latest state along each edge into `succ`, and their join: what holds on every
            // way in now, not what held on every way in so far (a loop's exit taken on its first
            // walk, before the loop's facts were found, would keep them out for good).
            let mut joined = if edges_in[succ] == 1 {
                edge
            } else {
                match arrived[succ].iter_mut().find(|(p, _)| *p == (bi, slot)) {
                    Some(e) => e.1 = edge,
                    None => arrived[succ].push(((bi, slot), edge)),
                }
                (arrived[succ].iter().skip(1)).fold(arrived[succ][0].1.clone(), |m, (_, e)| {
                    let mut x = meet(&m, e);
                    signed::related(&cx, &m, e, &mut x);
                    x
                })
            };
            // At a loop's head, reached again and again: widened, so that the walks end.
            if let (true, Some(old)) = (heads[succ], &ins[succ]) {
                arrivals[succ] += 1;
                if arrivals[succ] > WIDEN_AFTER {
                    joined = widen(old, &joined, func);
                }
            }
            if ins[succ].as_ref() != Some(&joined) {
                ins[succ] = Some(joined);
                work.insert((rank[succ], succ));
            }
        }
    }
    let mut decisions = vec![];
    for (bi, state) in ins.into_iter().enumerate() {
        let Some(state) = state else {
            continue;
        };
        let out = transfer_block(&cx, &tracked, bi, state);
        let Terminator::Branch {
            cond: Operand::Copy(c),
            ..
        } = &func.blocks[bi].term
        else {
            continue;
        };
        if !c.proj.is_empty() {
            continue;
        }
        let Some(cond) = out.conds.iter().find(|k| k.c == c.local.0).cloned() else {
            continue;
        };
        if let Some(v) = decide(&out, &cond) {
            decisions.push((bi, v));
        }
    }
    decisions
}

/// Locals this pass reasons about: integers and bools never given away by address (signed ones
/// as casts of unsigned values, and as the `u64` they are cast to).
fn tracked_locals(func: &Function, whole: &[bool]) -> Vec<bool> {
    let bounds = whole::bounds_of_whole(func, whole);
    let mut t: Vec<bool> = func
        .locals
        .iter()
        .enumerate()
        .map(|(i, l)| {
            unsigned(l.ty) || l.ty.is_signed() || l.ty == Ty::Bool || whole[i] || bounds[i]
        })
        .collect();
    for b in &func.blocks {
        for s in &b.stmts {
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                if let Some(x) = t.get_mut(p.local.0 as usize) {
                    *x = false;
                }
            }
        }
    }
    // Only the backward slice of the comparisons and branch conditions: the states stay small
    // in large functions, where most locals never reach a comparison.
    let mut rel = vec![false; t.len()];
    // Marks an operand's local; whether it was new.
    let mark = |rel: &mut Vec<bool>, op: &Operand| -> bool {
        if let Operand::Copy(p) = op {
            if p.proj.is_empty() {
                if let Some(x) = rel.get_mut(p.local.0 as usize) {
                    let new = !*x;
                    *x = true;
                    return new;
                }
            }
        }
        false
    };
    for b in &func.blocks {
        for s in &b.stmts {
            if let Stmt::Assign(
                pl,
                Rvalue::Binary(BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, x, y),
            ) = s
            {
                if pl.proj.is_empty() {
                    rel[pl.local.0 as usize] = true;
                }
                mark(&mut rel, x);
                mark(&mut rel, y);
            }
            // A value written into a field of an aggregate local (`xs.1 = l + 1`, a push's new
            // length): what a check later compares the field with.
            if let Stmt::Assign(pl, Rvalue::Use(op)) = s {
                if matches!(pl.proj.as_slice(), [Proj::Field(_)])
                    && matches!(func.locals[pl.local.0 as usize].ty, Ty::Agg(_))
                {
                    mark(&mut rel, op);
                }
            }
        }
        if let Terminator::Branch { cond, .. } = &b.term {
            mark(&mut rel, cond);
        }
    }
    loop {
        let mut changed = false;
        for b in &func.blocks {
            for s in &b.stmts {
                let Stmt::Assign(pl, rv) = s else { continue };
                if !pl.proj.is_empty() || !rel[pl.local.0 as usize] {
                    continue;
                }
                match rv {
                    Rvalue::Use(op) | Rvalue::Cast(op, _) | Rvalue::Unary(_, op) => {
                        changed |= mark(&mut rel, op);
                    }
                    Rvalue::Binary(_, x, y) => {
                        changed |= mark(&mut rel, x);
                        changed |= mark(&mut rel, y);
                    }
                    _ => {}
                }
            }
        }
        if !changed {
            break;
        }
    }
    for (x, r) in t.iter_mut().zip(&rel) {
        *x &= *r;
    }
    t
}

/// Each block's position in a reverse postorder of the CFG from the entry (unreachable
/// blocks last).
pub(crate) fn rpo_rank(func: &Function) -> Vec<usize> {
    let n = func.blocks.len();
    let mut post = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    // Iterative DFS: (block, index of the next successor to visit).
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    seen[0] = true;
    while let Some(&mut (b, ref mut i)) = stack.last_mut() {
        let succ = successors(&func.blocks[b].term);
        if let Some(s) = succ.get(*i) {
            *i += 1;
            let s = s.0 as usize;
            if s < n && !seen[s] {
                seen[s] = true;
                stack.push((s, 0));
            }
        } else {
            post.push(b);
            stack.pop();
        }
    }
    let mut rank = vec![usize::MAX; n];
    for (r, b) in post.iter().rev().enumerate() {
        rank[*b] = r;
    }
    rank
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod merged_tests;

#[cfg(test)]
mod append_tests;

#[cfg(test)]
mod held_tests;

#[cfg(test)]
mod loop_tests;

#[cfg(test)]
mod whole_tests;
