//! The zeroing a string's drop leaves in a local that no path reads again goes (#4099).
//!
//! Lowering drops a string (velt_vir `lower/strings.rs` `str_drop`) by calling std's `strDrop` for a
//! heap string, which gives up its count, and by zeroing the three words of every string after
//! it, in place: `l.0 = 0; l.1 = 0; l.2 = 0`. The zero makes the local the empty string, so a
//! later read or a second drop (a cleanup pad, a loop's next drop) sees nothing to own. Where the
//! local dies there, the stores are dead, but LLVM keeps them: the local's address goes to
//! std's `strDrop` on the heap path, so its slot is memory. In a loop that makes a short-lived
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
//! One backward liveness pass decides every store of the function: bit sets of the candidate
//! locals, [`CHUNK`] candidates at a time, only for the blocks a path from a candidate's zero
//! stores can reach (`dropped_zeros_live.rs`). Its work follows the blocks where candidates
//! matter, not a walk to the function's end from every drop.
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
use live::{Cfg, Live, Scratch, NONE};

/// The candidates one liveness pass tracks: a set is one word, so a block's set costs as much as
/// it would for one candidate, and a chunk's work is its own candidates' blocks.
const CHUNK: usize = 64;

/// The work a function's liveness may do, per block and statement: past it, the candidates left
/// keep their zero stores (a store kept is never wrong). Far above what any shape but strings
/// live across one long loop body needs, which would otherwise cost a pass over the body for
/// every chunk.
const BUDGET: usize = 3;

/// The most candidates one pointer local may point to (`dead_stores`).
const SHARED: usize = 8;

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

/// The zero stores of `func` no path reads (block, statement), and the liveness's work (block
/// visits, seeds, decisions and set words: the tests bound it).
fn dead_stores(rt: &Runtime, func: &Function) -> (Vec<(usize, usize)>, usize) {
    // Most functions zero no string local: nothing else to do for them.
    let mut zeros: Vec<(u32, usize)> = vec![];
    for (b, block) in func.blocks.iter().enumerate() {
        for s in &block.stmts {
            if let Some(l) = zero_store(func, s) {
                zeros.push((l.0, b));
            }
        }
    }
    if zeros.is_empty() {
        return (vec![], 0);
    }
    zeros.sort_unstable();
    zeros.dedup();
    let flows = Flows::of(rt, func, &Usage::of(func));
    let cfg = Cfg::of(func);
    let n = func.locals.len();
    // The candidates: each zeroed local whose address stays where the analysis sees it, with its
    // pointers, its zero stores' blocks and its floor (`live::Cfg::floor`).
    // A walk stamps the locals it took with a mark no other walk uses.
    let mut stamp = vec![0u32; n];
    let mut mark = 0u32;
    let mut cands: Vec<Cand> = vec![];
    let mut at = 0;
    while at < zeros.len() {
        let l = zeros[at].0;
        let end = at + zeros[at..].iter().take_while(|z| z.0 == l).count();
        let blocks: Vec<usize> = zeros[at..end].iter().map(|z| z.1).collect();
        at = end;
        mark += 1;
        if let Some(ptrs) = flows.pointers(Local(l), &mut stamp, mark) {
            let low = blocks.iter().map(|&b| cfg.rpo[b]).min().unwrap_or(0);
            let floor = cfg.floor(low);
            cands.push(Cand {
                local: Local(l),
                ptrs,
                blocks,
                floor,
                named: vec![],
                stmts: vec![],
            });
        }
    }
    // A pointer that may point to many candidates (one address temporary reused for each
    // string) would put every block naming it on all their lists: those candidates keep their
    // zeros, so the walk below costs at most `SHARED` entries a mention.
    let mut sharing = vec![0usize; n];
    for cand in &cands {
        for q in &cand.ptrs {
            sharing[q.0 as usize] += 1;
        }
    }
    cands.retain(|c| c.ptrs.iter().all(|q| sharing[q.0 as usize] <= SHARED));
    // One walk: the blocks that name each candidate, or a pointer to one, at or above its floor.
    let mut owner: Vec<u32> = vec![NONE; n];
    let mut pointees: Vec<Vec<u32>> = vec![vec![]; n];
    for (c, cand) in cands.iter().enumerate() {
        owner[cand.local.0 as usize] = c as u32;
        for q in &cand.ptrs {
            pointees[q.0 as usize].push(c as u32);
        }
    }
    for (b, block) in func.blocks.iter().enumerate() {
        let rpo = cfg.rpo[b];
        let mut note = |l: Local, at: Option<u32>| {
            let own = Some(owner[l.0 as usize]).filter(|&c| c != NONE);
            for c in own
                .into_iter()
                .chain(pointees[l.0 as usize].iter().copied())
            {
                let cand = &mut cands[c as usize];
                if rpo < cand.floor {
                    continue;
                }
                if cand.named.last() != Some(&b) {
                    cand.named.push(b);
                }
                if let Some(si) = at {
                    let here = (b as u32, si);
                    if cand.stmts.last() != Some(&here) {
                        cand.stmts.push(here);
                    }
                }
            }
        };
        for (si, st) in block.stmts.iter().enumerate() {
            live::stmt_locals(st, &mut |l| note(l, Some(si as u32)));
        }
        live::term_locals(&block.term, &mut |l| note(l, None));
    }
    // Chunks of candidates in the order of their floors, so a chunk's blocks lie together.
    cands.sort_by_key(|c| c.floor);
    let (mut dead, mut work) = (vec![], 0);
    let mut st = Scratch::new(func.blocks.len());
    let mut idx: Vec<u32> = vec![NONE; n];
    let mut ptr_to: Vec<Vec<u32>> = vec![vec![]; n];
    let (mut floors, mut seeds, mut zero_blocks) = (vec![], vec![], vec![]);
    let mut rel: Vec<(u32, u32)> = vec![];
    // The work allowed: a chunk that would pass it, and every chunk after, keep their zeros.
    let stmts: usize = func.blocks.iter().map(|b| b.stmts.len()).sum();
    let budget = BUDGET * (func.blocks.len() + stmts);
    for chunk in cands.chunks(CHUNK) {
        floors.clear();
        seeds.clear();
        zero_blocks.clear();
        rel.clear();
        for (i, cand) in chunk.iter().enumerate() {
            idx[cand.local.0 as usize] = i as u32;
            for q in &cand.ptrs {
                ptr_to[q.0 as usize].push(i as u32);
            }
            floors.push(cand.floor);
            seeds.extend_from_slice(&cand.named);
            zero_blocks.extend_from_slice(&cand.blocks);
            rel.extend_from_slice(&cand.stmts);
        }
        zero_blocks.sort_unstable();
        zero_blocks.dedup();
        rel.sort_unstable();
        rel.dedup();
        let live = Live {
            func,
            cfg: &cfg,
            idx: &idx,
            ptr_to: &ptr_to,
            floors: &floors,
            rel: &rel,
            words: chunk.len().div_ceil(64),
        };
        let spent = live.decide(
            &mut st,
            &mut seeds,
            &zero_blocks,
            budget.saturating_sub(work),
            &mut dead,
        );
        for cand in chunk {
            idx[cand.local.0 as usize] = NONE;
            for q in &cand.ptrs {
                ptr_to[q.0 as usize].clear();
            }
        }
        match spent {
            Ok(w) => work += w,
            Err(w) => {
                work += w;
                break;
            }
        }
    }
    (dead, work)
}

/// A zeroed string local the liveness decides.
struct Cand {
    local: Local,
    /// The locals that may point to it.
    ptrs: Vec<Local>,
    /// The blocks of its zero stores.
    blocks: Vec<usize>,
    /// The lowest block number (reverse postorder) a path from its zero stores reaches.
    floor: u32,
    /// The blocks at or above its floor that name it or a pointer to it.
    named: Vec<usize>,
    /// The statements (block, index) there that do.
    stmts: Vec<(u32, u32)>,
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

#[path = "dropped_zeros_live.rs"]
mod live;

#[cfg(test)]
#[path = "dropped_zeros_live_tests.rs"]
mod live_tests;
#[cfg(test)]
#[path = "dropped_zeros_tests.rs"]
mod tests;
