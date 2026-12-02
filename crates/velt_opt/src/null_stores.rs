//! Null stores no read sees. Lowering gives a pointer local with a release (a function value's
//! environment) a null at the start of the function, so that its drop can test it; when every
//! read comes after the one other assignment, the null is never seen, but makes the local one
//! with two definitions, which `copyprop` and `addr_forward` leave alone. `sroa` zeroes the
//! fields of an aggregate written field by field the same way.
//!
//! A candidate is a pointer register assigned once from an address or a copy of a register
//! assigned once, and otherwise only null. A forward dataflow finds the candidates a null
//! reaches a read of; the others' null stores are removed.

use velt_vir::vir::{Const, Function, Local, Operand, Place, Rvalue, Stmt, Ty};

use crate::locals::{as_register, Usage};
use crate::srclocs::retain_stmts;
use crate::visit::{derefs, stmt_places, successors, term_places, PlaceUse};

/// Candidates handled in one go: a bit of a word each.
const BATCH: usize = 64;

/// Remove the null stores of `func` no read sees; returns whether any was.
pub(crate) fn run(func: &mut Function) -> bool {
    let candidates = candidates(func);
    let mut changed = false;
    for batch in candidates.chunks(BATCH) {
        changed |= run_batch(func, batch);
    }
    changed
}

/// Whether `s` is `p = null`, and `p`.
fn null_store(s: &Stmt) -> Option<Local> {
    match s {
        Stmt::Assign(p, Rvalue::Use(Operand::Const(Const::Int(0), Ty::Ptr)))
            if p.proj.is_empty() =>
        {
            Some(p.local)
        }
        _ => None,
    }
}

fn candidates(func: &Function) -> Vec<Local> {
    let mut nulls = vec![0u32; func.locals.len()];
    let stmts = || func.blocks.iter().flat_map(|b| &b.stmts);
    let mut any = false;
    for l in stmts().filter_map(null_store) {
        nulls[l.0 as usize] += 1;
        any = true;
    }
    if !any {
        return vec![];
    }
    let usage = Usage::of(func);
    let mut out = vec![];
    for s in stmts() {
        let Stmt::Assign(dst, rv) = s else { continue };
        let Some(p) = as_register(&usage, dst) else {
            continue;
        };
        let of_nulls = nulls[p.0 as usize];
        let one_other = of_nulls > 0
            && p.0 as usize >= func.params.len()
            && usage.get(p).defs == of_nulls + 1
            && func.locals[p.0 as usize].debug.is_none();
        // The value lowering gives such a local. Only the shape: removing a null no read sees
        // is right whatever the other value, and a copy of `p` itself is a copy of a local
        // assigned more than once.
        let value = match rv {
            Rvalue::AddrOf(target) => !derefs(target),
            Rvalue::Use(Operand::Copy(src)) => {
                as_register(&usage, src).is_some_and(|q| usage.get(q).defs <= 1)
            }
            _ => false,
        };
        if one_other && value {
            out.push(p);
        }
    }
    out
}

fn run_batch(func: &mut Function, batch: &[Local]) -> bool {
    let mut bits = vec![0u64; func.locals.len()];
    for (i, l) in batch.iter().enumerate() {
        bits[l.0 as usize] = 1 << i;
    }
    let seen = seen(func, &bits);
    let mut changed = false;
    for bi in 0..func.blocks.len() {
        changed |= retain_stmts(func, bi, |s| {
            null_store(s).is_none_or(|l| bits[l.0 as usize] & !seen == 0)
        });
    }
    changed
}

/// The candidates some read of which can see a null store.
fn seen(func: &Function, bits: &[u64]) -> u64 {
    let mut null_in = vec![0u64; func.blocks.len()];
    let mut work: Vec<usize> = (0..func.blocks.len()).rev().collect();
    let mut queued = vec![true; func.blocks.len()];
    let mut seen = 0;
    while let Some(b) = work.pop() {
        queued[b] = false;
        let mut null = null_in[b];
        let block = &func.blocks[b];
        for s in &block.stmts {
            stmt_places(s, &mut |p, use_| seen |= read(bits, p, use_) & null);
            match s {
                Stmt::Assign(p, _) if p.proj.is_empty() => {
                    let bit = bits[p.local.0 as usize];
                    match null_store(s) {
                        Some(_) => null |= bit,
                        None => null &= !bit,
                    }
                }
                _ => {}
            }
        }
        term_places(&block.term, &mut |p, use_| {
            seen |= read(bits, p, use_) & null
        });
        for next in successors(&block.term) {
            let next = next.0 as usize;
            if null & !null_in[next] != 0 {
                null_in[next] |= null;
                if !std::mem::replace(&mut queued[next], true) {
                    work.push(next);
                }
            }
        }
    }
    seen
}

/// The bit of the candidate that using `p` so reads.
fn read(bits: &[u64], p: &Place, use_: PlaceUse) -> u64 {
    if use_ == PlaceUse::Read || derefs(p) {
        bits[p.local.0 as usize]
    } else {
        0
    }
}

#[cfg(test)]
mod tests;
