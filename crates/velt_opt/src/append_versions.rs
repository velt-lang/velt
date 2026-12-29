//! A loop whose array writes may append runs as two copies: the original, where an append
//! leaves for the copy, and the copy, which keeps the appends; or, where `invariant_reads` can
//! deal with them, it keeps its appends as a detour that returns into the loop.
//!
//! A write at an index of an array (`xs[i] = v`) appends where `i` is the array's length
//! (lowering's `assign_at_length`): a call of a `_Garray_append_*` function on that rare path.
//! Where the call merges back into the loop, nothing knows any more what the array header, the
//! fields or the elements hold: the loop reloads them on every iteration, and `invariant_reads`
//! and LLVM leave it alone as a loop that may call anything. Here the append's block jumps to its
//! twin in a copy instead, so the original loop has no call left on that path. What a run does
//! is unchanged: both copies do the same steps, only where an append sends it differs.
//!
//! Per loop (the innermost one around an append), two copies are made: of the loop, and of the
//! rest of an iteration after its appends (what they reach in the loop without passing the
//! head), which goes on into the copied loop at its head. Every append of the loop jumps to its
//! twin in the second copy. So a copy enters a loop only at its head, and the function's loops
//! stay natural ones (`invariant_reads::natural_loops`), which the passes after this one need.
//! The copied loop leaves through the original exits: an outer loop's next iteration runs the
//! original inner loop again.
//!
//! Where all of an iteration up to the append writes no memory, calls nothing and sets no local
//! the head needs (a value the loop carries), the append jumps to the copy's head instead
//! ([`restarts_iteration`]): the copy runs that iteration again from its start, so the original
//! loop's exits keep only what the head needs live (in a shift loop `a[i] = a[i - 1]`, keeping
//! the rest of the iteration's values alive cost LLVM a worse induction variable). Each append
//! is decided on its own: of two stores in a row (`v[i] = a; v[i + 1] = b`), the first starts
//! over and the second, after a write, goes on. If the first went on too, `b`'s parts would be
//! live across its call, and an inner loop computing them would keep them in memory (Cranelift).
//!
//! **A detour instead of a copy.** A loop `invariant_reads` takes its reads out of with the
//! appends in (it writes nothing but elements, calls nothing but appends, and tests only
//! counters: `invariant_reads::keeps_appends`) keeps its appends where they are: that pass reads
//! the header and field values again after each append, the only thing an append changes for
//! it, and the loop goes on in the same code. Copying it would keep the copy's values alive on
//! every exit of the loop for nothing. Only loops of at most [`MAX_COPY_LOOP`] blocks are copied
//! anyway, where the call and the reads after it would weigh on every iteration. So are those
//! where a float an inner loop computes is live across an append ([`holds_inner_floats`]):
//! Cranelift would keep it in memory in the inner loop because of the call, which saves few
//! float registers for its caller, or none (x86-64 System V). An integer has registers that
//! stay as they are over a call, so it keeps the detour.
//!
//! **A loop too large to copy** (a matrix written element by element, inlined twice, is over
//! 1,200 statements) gets only the second copy, of the rest of an iteration, at most
//! [`MAX_REST`]. It goes on at the loop's own head: the loop keeps the calls, but the way through
//! an iteration that appends nothing meets none of them, so the values it holds in registers stay
//! there and `check_spans` can test the indexes of its writes at once.
//!
//! **Appends outside every loop**, [`MIN_OUTSIDE`] or more of them, are treated the same: what
//! follows the first of them, at most [`MAX_TAIL`] and without a loop, is copied to the function's
//! end. A function that writes a few elements is often called from a loop it isn't inlined into.
//! One append alone is left as it is.
//!
//! A function grows by at most its own size or [`MAX_COPIED`], whichever is more, in
//! statements and terminators; the loops are taken smallest first while they fit.

use velt_vir::vir::{BlockId, Callee, Function, Local, Operand, Place, Rvalue, Stmt, Terminator};

use crate::invariant_reads::{clean_loops, Loop};
use crate::map_probe::region::{predecessors, Dominators};
use crate::visit::{stmt_places, successors, successors_mut, term_places};

/// The largest loop (in blocks) that is copied rather than kept as a detour, where both may
/// be: in a loop this small (a copy or shift loop, `a[i] = a[i - 1]`), the detour's call and
/// the reads after it weigh on every iteration as LLVM compiles it.
pub(crate) const MAX_COPY_LOOP: usize = 8;

/// The most statements and terminators copied into a function smaller than this.
pub(crate) const MAX_COPIED: usize = 2000;

/// The fewest appends outside every loop that what follows them is copied for.
pub(crate) const MIN_OUTSIDE: usize = 2;

/// The most statements and terminators copied of an iteration whose loop is too large to copy.
pub(crate) const MAX_REST: usize = 4000;

/// The most statements and terminators copied for appends outside every loop.
pub(crate) const MAX_TAIL: usize = 1500;

/// Per function of the program, whether it is an append (`velt_vir::ARRAY_APPEND_PREFIX`).
pub(crate) fn appends(funcs: &[Function]) -> Vec<bool> {
    funcs.iter().map(crate::inline::is_append).collect()
}

/// Per function, whether it is one `served` optimizes that calls an append (and is none).
pub(crate) fn callers(appends: &[bool], funcs: &[Function], served: crate::Served) -> Vec<bool> {
    (funcs.iter().enumerate())
        .map(|(i, f)| {
            appends.get(i) != Some(&true)
                && served.optimizes(f)
                && f.blocks.iter().any(|b| calls_append(appends, &b.term))
        })
        .collect()
}

/// The appends' bodies, by function index, to inline from.
pub(crate) fn bodies(
    appends: &[bool],
    funcs: &[Function],
) -> rustc_hash::FxHashMap<usize, Function> {
    (funcs.iter().enumerate())
        .filter(|(i, _)| appends.get(*i) == Some(&true))
        .map(|(i, f)| (i, f.clone()))
        .collect()
}

/// Give each append's block its own local for the array's address it passes (`a = &xs` in
/// the block, then `append(a, v)`), where the copies left one local assigned in several of
/// them: `addr_forward` follows an address assigned once, so that once the appends are
/// inlined, `sroa` can split the array again. Only a local nothing but such blocks mentions,
/// each with just that assignment and that argument, is renamed.
pub(crate) fn fresh_addresses(appends: &[bool], func: &mut Function) {
    let sites: Vec<usize> = (0..func.blocks.len())
        .filter(|&b| calls_append(appends, &func.blocks[b].term))
        .collect();
    let mentions = |func: &Function, b: usize, l: Local| {
        let mut n = 0;
        let mut count = |p: &Place, _| n += usize::from(p.local == l);
        for st in &func.blocks[b].stmts {
            stmt_places(st, &mut count);
        }
        term_places(&func.blocks[b].term, &mut count);
        n
    };
    // The address locals of each site: assigned `&…` in the block, passed to the call.
    let addresses = |func: &Function, b: usize| -> Vec<(usize, Local)> {
        let Terminator::Call { args, .. } = &func.blocks[b].term else {
            return vec![];
        };
        (func.blocks[b].stmts.iter().enumerate())
            .filter_map(|(i, st)| match st {
                Stmt::Assign(d, Rvalue::AddrOf(_)) if d.proj.is_empty() => Some((i, d.local)),
                _ => None,
            })
            .filter(|(_, l)| args.contains(&Operand::Copy(Place::local(*l))))
            .collect()
    };
    let mut seen: Vec<Local> = vec![];
    for &s in &sites {
        for (_, l) in addresses(func, s) {
            if seen.contains(&l) {
                continue;
            }
            seen.push(l);
            let holders: Vec<usize> = (0..func.blocks.len())
                .filter(|&b| mentions(func, b, l) > 0)
                .collect();
            let shaped = |b: &usize| {
                sites.contains(b)
                    && mentions(func, *b, l) == 2
                    && addresses(func, *b).iter().any(|&(_, a)| a == l)
            };
            if holders.len() < 2 || !holders.iter().all(shaped) {
                continue;
            }
            for &b in &holders[1..] {
                let fresh = Local(func.locals.len() as u32);
                func.locals.push(func.locals[l.0 as usize].clone());
                let block = &mut func.blocks[b];
                for st in &mut block.stmts {
                    if let Stmt::Assign(d, Rvalue::AddrOf(_)) = st {
                        if d.local == l && d.proj.is_empty() {
                            d.local = fresh;
                        }
                    }
                }
                if let Terminator::Call { args, .. } = &mut block.term {
                    for a in args.iter_mut() {
                        if *a == Operand::Copy(Place::local(l)) {
                            *a = Operand::Copy(Place::local(fresh));
                        }
                    }
                }
            }
        }
    }
}

/// The locals of a function that hold the address of a local all through it, one bit each: no
/// parameter, set by no call, assigned once, `a = &x` with `x` a local, wherever that is (copy
/// propagation may have moved it to the entry). Inlining a call changes none of them.
pub(crate) struct LocalAddresses(Vec<bool>);

impl LocalAddresses {
    pub(crate) fn of(func: &Function) -> Self {
        let mut assigned = vec![false; func.locals.len()];
        let mut address = vec![false; func.locals.len()];
        assigned[..func.params.len()].fill(true);
        let mut assign = |d: &Place, is: bool| {
            let l = d.local.0 as usize;
            address[l] = is && !assigned[l];
            assigned[l] = true;
        };
        for b in &func.blocks {
            for st in &b.stmts {
                if let Stmt::Assign(d, rv) = st {
                    let addr = matches!(rv, Rvalue::AddrOf(x) if x.proj.is_empty());
                    assign(d, addr && d.proj.is_empty());
                }
            }
            if let Terminator::Call { dest: Some(d), .. } = &b.term {
                assign(d, false);
            }
        }
        LocalAddresses(address)
    }

    /// Whether the append that block `b` calls appends to an array held in a local of `func`:
    /// its address argument is one of these locals.
    pub(crate) fn appended(&self, func: &Function, b: usize) -> bool {
        let Terminator::Call { args, .. } = &func.blocks[b].term else {
            return false;
        };
        let Some(Operand::Copy(a)) = args.first() else {
            return false;
        };
        a.proj.is_empty() && self.0.get(a.local.0 as usize) == Some(&true)
    }
}

/// The block's terminator calls an append.
fn calls_append(appends: &[bool], term: &Terminator) -> bool {
    match term {
        Terminator::Call {
            callee: Callee::Func(f),
            ..
        } => appends.get(f.0 as usize) == Some(&true),
        _ => false,
    }
}

/// Copy the loops around the appends of `func` (module doc); whether anything changed.
pub(crate) fn run(
    appends: &[bool],
    (aggs, kinds): (&[velt_vir::vir::AggLayout], &crate::invariant_reads::Kinds),
    func: &mut Function,
) -> bool {
    let n = func.blocks.len();
    let sites: Vec<usize> = (0..n)
        .filter(|&b| calls_append(appends, &func.blocks[b].term))
        .collect();
    if sites.is_empty() {
        return false;
    }
    let preds = predecessors(func);
    let doms = Dominators::new(func, &preds);
    let (loops, all) = clean_loops(func, &preds, &doms);
    // The loops that keep their appends as a detour (module doc): `invariant_reads` takes
    // their reads out with the appends in, they are larger than a copy loop, and no float
    // of an inner loop is live across an append.
    let detours = crate::invariant_reads::keeps_appends(aggs, kinds, func, (&loops, &doms));
    let keeps: Vec<bool> = (detours.into_iter().zip(&loops))
        .map(|(d, l)| d && l.size > MAX_COPY_LOOP && !holds_inner_floats(func, &loops, l, &sites))
        .collect();
    let weight = |body: &[bool]| -> usize {
        (0..n)
            .filter(|&b| body[b])
            .map(|b| func.blocks[b].stmts.len() + 1)
            .sum()
    };
    // Per loop (the innermost around an append), its appends.
    let mut by_loop: Vec<(usize, Vec<usize>)> = vec![];
    for &s in sites.iter().filter(|&&s| doms.dominates(s, s)) {
        let inner = (loops.iter().enumerate())
            .filter(|(_, l)| l.body[s])
            .min_by_key(|(_, l)| l.size);
        if let Some((i, _)) = inner.filter(|(i, _)| !keeps[*i]) {
            match by_loop.iter_mut().find(|(l, _)| *l == i) {
                Some((_, v)) => v.push(s),
                None => by_loop.push((i, vec![s])),
            }
        }
    }
    by_loop.sort_by_key(|(l, _)| loops[*l].size);
    let mut budget = MAX_COPIED.max(weight(&vec![true; n]));
    // Per loop: the rest of its iterations, its appends, and whether the loop is copied too.
    let mut plans: Vec<(&Loop, Vec<bool>, Vec<usize>, bool)> = vec![];
    let mut restarts: Vec<usize> = vec![];
    for (l, sites) in by_loop {
        let lp = &loops[l];
        // The appends that start their iteration over in the copy, and those that go on in it.
        let (again, on): (Vec<usize>, Vec<usize>) =
            (sites.iter().copied()).partition(|&s| restarts_iteration(func, lp, s));
        let after = rest(func, lp, &on);
        let cost = weight(&lp.body) + weight(&after);
        if cost <= budget {
            budget -= cost;
            restarts.extend(&again);
            plans.push((lp, after, sites, true));
            continue;
        }
        // Too large: only the rest of an iteration, which goes on at the loop's own head. An append
        // in the head has no rest (that is the whole loop) and stays as it is.
        let sites: Vec<usize> = sites.into_iter().filter(|&s| s != lp.head).collect();
        let after = rest(func, lp, &sites);
        let cost = weight(&after);
        if !sites.is_empty() && cost <= budget.min(MAX_REST) {
            budget -= cost;
            plans.push((lp, after, sites, false));
        }
    }
    // The appends outside every loop: what follows the first of them runs in a copy too, once
    // one of them appended (module doc).
    let outside: Vec<usize> = (sites.iter().copied())
        .filter(|&s| all && doms.dominates(s, s) && !loops.iter().any(|l| l.body[s]))
        .collect();
    let tail = after_appends(func, &loops, &outside)
        .filter(|tail| outside.len() >= MIN_OUTSIDE && weight(tail) <= budget.min(MAX_TAIL));
    if plans.is_empty() && tail.is_none() {
        return false;
    }
    // All copies are made from the blocks as they are, before any append is sent to its twin.
    let mut twins: Vec<(usize, BlockId)> = vec![];
    for (lp, after, sites, whole) in &plans {
        let head = match whole {
            true => {
                let copy = copy_region(func, n, &lp.body, &|_| None);
                BlockId(copy[lp.head].expect("ICE: a loop's head is in its copy"))
            }
            false => BlockId(lp.head as u32),
        };
        let tail = copy_region(func, n, after, &|i| (i == lp.head).then_some(head));
        for &s in sites {
            let twin = match restarts.contains(&s) {
                true => head,
                false => BlockId(tail[s].expect("ICE: an append is in the rest of its iteration")),
            };
            twins.push((s, twin));
        }
    }
    if let Some(tail) = &tail {
        let copy = copy_region(func, n, tail, &|_| None);
        for &s in &outside {
            let twin = copy[s].expect("ICE: an append is in the copy of what follows it");
            twins.push((s, BlockId(twin)));
        }
    }
    for (s, twin) in twins {
        let block = &mut func.blocks[s];
        block.stmts.clear();
        block.term = Terminator::Goto(twin);
        if let Some(locs) = func.locs.get_mut(s) {
            let at = locs.last().copied().flatten();
            *locs = vec![at];
        }
    }
    true
}

/// The blocks from the appends `outside` (blocks in no loop) on, to the function's end; `None`
/// where a loop is among them.
fn after_appends(func: &Function, loops: &[Loop], outside: &[usize]) -> Option<Vec<bool>> {
    let mut body = vec![false; func.blocks.len()];
    let mut work = outside.to_vec();
    while let Some(b) = work.pop() {
        if b >= body.len() || std::mem::replace(&mut body[b], true) {
            continue;
        }
        if loops.iter().any(|l| l.body[b]) {
            return None;
        }
        work.extend((successors(&func.blocks[b].term).iter()).map(|t| t.0 as usize));
    }
    Some(body)
}

/// Whether a float local that a loop inside `lp` sets is live after one of the appends (the blocks
/// `sites`) of `lp`: `for j { a += …; b += … } v[i] = a; v[i + 1] = b`, `b` at the first append.
fn holds_inner_floats(func: &Function, loops: &[Loop], lp: &Loop, sites: &[usize]) -> bool {
    let mut set: Vec<Local> = vec![];
    let mut seen = vec![false; func.locals.len()];
    for b in (0..lp.body.len()).filter(|&b| lp.body[b]) {
        if !(loops.iter()).any(|i| i.head != lp.head && lp.body[i.head] && i.body[b]) {
            continue;
        }
        let block = &func.blocks[b];
        let mut add = |d: &Place| {
            let ty = func.locals[d.local.0 as usize].ty;
            let float = ty.is_float() || ty == velt_vir::vir::Ty::V128;
            if float && d.proj.is_empty() && !std::mem::replace(&mut seen[d.local.0 as usize], true)
            {
                set.push(d.local);
            }
        };
        for st in &block.stmts {
            if let Stmt::Assign(d, _) = st {
                add(d);
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            add(d);
        }
    }
    (sites.iter().filter(|&&s| lp.body[s]))
        .flat_map(|&s| successors(&func.blocks[s].term))
        .any(|next| set.iter().any(|&l| live_at(func, next.0 as usize, l)))
}

/// Whether the iteration of `lp` up to the append in block `site` can run again from the head:
/// on every way there from the head, nothing writes memory or calls anything, and no local
/// assigned is live at the head (a value the loop carries). The copy then starts the iteration
/// over at its head, with only what the head needs live, instead of going on from the append.
fn restarts_iteration(func: &Function, lp: &Loop, site: usize) -> bool {
    let n = lp.body.len();
    // The blocks on a way from the head to `site` that does not pass the head again.
    let mut from = vec![false; n];
    let mut work = vec![lp.head];
    while let Some(b) = work.pop() {
        if b < n && lp.body[b] && !std::mem::replace(&mut from[b], true) && b != site {
            for t in successors(&func.blocks[b].term) {
                if t.0 as usize != lp.head {
                    work.push(t.0 as usize);
                }
            }
        }
    }
    let preds = predecessors(func);
    let mut to = vec![false; n];
    let mut work = vec![site];
    while let Some(b) = work.pop() {
        if b < n && from[b] && !std::mem::replace(&mut to[b], true) && b != lp.head {
            work.extend(preds[b].iter().copied());
        }
    }
    let prefix: Vec<usize> = (0..n).filter(|&b| to[b] && b != site).collect();
    let mut assigned: Vec<Local> = vec![];
    for &b in &prefix {
        let block = &func.blocks[b];
        for st in &block.stmts {
            match st {
                Stmt::Assign(d, _) if d.proj.is_empty() => assigned.push(d.local),
                Stmt::Nop => {}
                _ => return false,
            }
        }
        if !matches!(block.term, Terminator::Goto(_) | Terminator::Branch { .. }) {
            return false;
        }
    }
    let usage = crate::locals::Usage::of(func);
    !assigned
        .iter()
        .any(|&l| usage.get(l).address_taken || live_at(func, lp.head, l))
}

/// Whether local `l` may be read, starting at block `head`, before it is assigned whole.
fn live_at(func: &Function, head: usize, l: Local) -> bool {
    let n = func.blocks.len();
    let mut seen = vec![false; n];
    let mut work = vec![head];
    while let Some(b) = work.pop() {
        if b >= n || std::mem::replace(&mut seen[b], true) {
            continue;
        }
        let block = &func.blocks[b];
        let mut killed = false;
        for st in &block.stmts {
            let (mut read, mut write) = (false, false);
            stmt_places(st, &mut |p, u| {
                if p.local == l {
                    match u {
                        crate::visit::PlaceUse::Write if p.proj.is_empty() => write = true,
                        _ => read = true,
                    }
                }
            });
            if read {
                return true;
            }
            if write {
                killed = true;
                break;
            }
        }
        if killed {
            continue;
        }
        let mut read = false;
        term_places(&block.term, &mut |p, u| {
            read |=
                p.local == l && !matches!(u, crate::visit::PlaceUse::Write if p.proj.is_empty());
        });
        if read {
            return true;
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            if d.local == l && d.proj.is_empty() {
                continue;
            }
        }
        work.extend(successors(&block.term).iter().map(|t| t.0 as usize));
    }
    false
}

/// The rest of an iteration of `lp` after its appends in the blocks `sites`: the blocks of the
/// loop they reach without passing the head.
fn rest(func: &Function, lp: &Loop, sites: &[usize]) -> Vec<bool> {
    let mut body = vec![false; lp.body.len()];
    let mut work = sites.to_vec();
    while let Some(b) = work.pop() {
        let inside = lp.body.get(b) == Some(&true) && b != lp.head;
        if inside && !std::mem::replace(&mut body[b], true) {
            work.extend(
                successors(&func.blocks[b].term)
                    .iter()
                    .map(|t| t.0 as usize),
            );
        }
    }
    body
}

/// Append a copy of the blocks of `body` (among the first `n`): its edges inside the region go
/// to the copies, an edge out of it to block `i` to `out(i)` where that is some block, the
/// others where they went. Returns the map from the blocks to their copies.
fn copy_region(
    func: &mut Function,
    n: usize,
    body: &[bool],
    out: &dyn Fn(usize) -> Option<BlockId>,
) -> Vec<Option<u32>> {
    let mut map: Vec<Option<u32>> = vec![None; n];
    let mut next = func.blocks.len() as u32;
    for (b, m) in map.iter_mut().enumerate() {
        if body[b] {
            *m = Some(next);
            next += 1;
        }
    }
    for b in (0..n).filter(|&b| body[b]) {
        let mut block = func.blocks[b].clone();
        successors_mut(&mut block.term, &mut |t| {
            let i = t.0 as usize;
            if let Some(&Some(m)) = map.get(i) {
                *t = BlockId(m);
            } else if let Some(to) = out(i) {
                *t = to;
            }
        });
        func.blocks.push(block);
        if !func.locs.is_empty() {
            let locs = func.locs.get(b).cloned().unwrap_or_default();
            func.locs.push(locs);
        }
    }
    map
}

#[cfg(test)]
#[path = "append_versions_tests.rs"]
mod tests;
