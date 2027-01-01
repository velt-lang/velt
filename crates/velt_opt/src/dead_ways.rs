//! A pointer copied into a register that no way from there reads is not copied.
//!
//! What a function returns and the error it throws share one slot, and after inlining one register:
//! `r = text; … | r = error; …`, which only the error's way reads. `dce` keeps both stores, as `r` is
//! read somewhere, and the first looks like the object leaving the locals that hold it, so that the
//! count taken for the result stayed (`borrowed_copies::counted`). Run just before that pass.

#[cfg(test)]
#[path = "dead_ways_tests.rs"]
mod tests;

use velt_vir::vir::{Function, Local, Operand, Rvalue, Stmt, Ty};

use crate::locals::Usage;
use crate::visit::{derefs, stmt_places, successors, term_places, PlaceUse};

/// Drops such copies; whether there were any.
pub(crate) fn run(func: &mut Function) -> bool {
    let usage = Usage::of(func);
    let mut slot: Vec<Option<usize>> = vec![None; func.locals.len()];
    let mut n = 0;
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        let Some(l) = copied_into(func, &usage, s) else {
            continue;
        };
        slot[l.0 as usize].get_or_insert_with(|| {
            n += 1;
            n - 1
        });
    }
    if n == 0 {
        return false;
    }
    let live = Live {
        slot,
        words: n.div_ceil(64),
    };
    let ins = live.at_starts(func);
    let mut dead = vec![];
    for b in 0..func.blocks.len() {
        live.walk(func, b, live.at_end(func, b, &ins), |i, s, now| {
            let to = copied_into(func, &usage, s).and_then(|l| live.slot[l.0 as usize]);
            if to.is_some_and(|k| now[k / 64] >> (k % 64) & 1 == 0) {
                dead.push((b, i));
            }
        });
    }
    for &(b, i) in &dead {
        func.blocks[b].stmts[i] = Stmt::Nop;
    }
    !dead.is_empty()
}

/// The register `s` copies a pointer into, of those given more than one value.
fn copied_into(func: &Function, usage: &Usage, s: &Stmt) -> Option<Local> {
    let Stmt::Assign(to, Rvalue::Use(Operand::Copy(from))) = s else {
        return None;
    };
    let (i, u) = (to.local.0 as usize, usage.get(to.local));
    let decl = func.locals.get(i)?;
    let fits = to.proj.is_empty()
        && from.proj.is_empty()
        && i >= func.params.len()
        && decl.ty == Ty::Ptr
        && decl.debug().is_none()
        && usage.is_register(to.local)
        && u.defs > 1;
    fits.then_some(to.local)
}

/// Which of the registers asked about are read later, a bit for each.
struct Live {
    /// The bit of each local asked about.
    slot: Vec<Option<usize>>,
    words: usize,
}

impl Live {
    /// What is read later at the start of each block.
    fn at_starts(&self, func: &Function) -> Vec<Vec<u64>> {
        let mut ins = vec![vec![0; self.words]; func.blocks.len()];
        loop {
            let mut changed = false;
            for b in (0..func.blocks.len()).rev() {
                let now = self.walk(func, b, self.at_end(func, b, &ins), |_, _, _| {});
                changed |= now != ins[b];
                ins[b] = now;
            }
            if !changed {
                return ins;
            }
        }
    }

    fn at_end(&self, func: &Function, b: usize, ins: &[Vec<u64>]) -> Vec<u64> {
        let mut out = vec![0; self.words];
        for s in successors(&func.blocks[b].term) {
            for (o, i) in out.iter_mut().zip(&ins[s.0 as usize]) {
                *o |= i;
            }
        }
        out
    }

    /// Block `b` from its end, after which `now` are read: `each` is given every statement with what is
    /// read after it. Returns what is read from the block's start on.
    fn walk(
        &self,
        func: &Function,
        b: usize,
        mut now: Vec<u64>,
        mut each: impl FnMut(usize, &Stmt, &[u64]),
    ) -> Vec<u64> {
        let block = &func.blocks[b];
        let mut read = vec![];
        // (A call's own result isn't written where it unwinds: no end for what was there.)
        term_places(&block.term, &mut |p, use_| {
            if use_ != PlaceUse::Write || derefs(p) {
                read.extend(self.slot[p.local.0 as usize]);
            }
        });
        set(&mut now, &mut read);
        for (i, s) in block.stmts.iter().enumerate().rev() {
            each(i, s, &now);
            stmt_places(s, &mut |p, use_| {
                let Some(k) = self.slot[p.local.0 as usize] else {
                    return;
                };
                match use_ {
                    PlaceUse::Write if p.proj.is_empty() => now[k / 64] &= !(1 << (k % 64)),
                    _ => read.push(k),
                }
            });
            // (What a statement reads, it reads before it writes.)
            set(&mut now, &mut read);
        }
        now
    }
}

fn set(now: &mut [u64], read: &mut Vec<usize>) {
    read.drain(..).for_each(|k| now[k / 64] |= 1 << (k % 64));
}
