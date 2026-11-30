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
//!   to `l` ([`pointers`]: `&l` and its copies, casts and offsets), including handing one to a call
//!   (a second drop) or writing through one;
//! - the paths go through every successor, a call's unwind pad among them, and end at a return.
//!
//! A local whose address may be kept somewhere the walk does not see (stored but in a whole local
//! whose address is not taken, put in an aggregate, handed to a call that returns a pointer or
//! through a function pointer) keeps its stores, as do parameters. So a read after the drop,
//! which would see the zero, stays impossible: there is none to see it.

use velt_vir::vir::{Callee, Function, Local, Operand, Rvalue, Stmt, Terminator, Ty, STR_AGG};

use crate::locals::{place_ty, Usage};
use crate::visit::{stmt_operands, successors, term_operands};

/// Remove the dead zero stores of `func`'s string locals; returns whether any went.
pub(crate) fn run(func: &mut Function) -> bool {
    // Most functions zero no string local: nothing else to do for them.
    let any = (func.blocks.iter().flat_map(|b| &b.stmts)).any(|s| zero_store(func, s).is_some());
    if !any {
        return false;
    }
    let flows = Flows::of(func, &Usage::of(func));
    let mut dead: Vec<(usize, usize)> = vec![];
    let mut checked: Vec<Option<Option<Vec<bool>>>> = vec![None; func.locals.len()];
    for (b, block) in func.blocks.iter().enumerate() {
        let stmts = &block.stmts;
        let mut si = 0;
        while si < stmts.len() {
            let Some(l) = zero_store(func, &stmts[si]) else {
                si += 1;
                continue;
            };
            // A drop's stores come together (`l.0 = 0; l.1 = 0; l.2 = 0`): one walk from after
            // the last decides them all, as nothing between them uses `l`.
            let mut end = si + 1;
            while end < stmts.len() && zero_store(func, &stmts[end]) == Some(l) {
                end += 1;
            }
            let ptr = checked[l.0 as usize].get_or_insert_with(|| flows.pointers(l));
            if let Some(ptr) = ptr {
                if !used_after(func, l, ptr, b, end) {
                    dead.extend((si..end).map(|k| (b, k)));
                }
            }
            si = end;
        }
    }
    if dead.is_empty() {
        return false;
    }
    for (b, si) in dead {
        func.blocks[b].stmts[si] = Stmt::Nop;
    }
    true
}

/// The string local `l` when `s` is `l.k = 0`: a word of a local that is not a parameter.
fn zero_store(func: &Function, s: &Stmt) -> Option<Local> {
    let Stmt::Assign(dest, Rvalue::Use(Operand::Const(c, Ty::U64))) = s else {
        return None;
    };
    if !matches!(c, velt_vir::vir::Const::Int(0)) || dest.proj.len() != 1 {
        return None;
    }
    if !matches!(dest.proj[0], velt_vir::vir::Proj::Field(_)) {
        return None;
    }
    let l = dest.local;
    let is_param = (l.0 as usize) < func.params.len();
    let is_string = func.locals.get(l.0 as usize).map(|d| d.ty) == Some(Ty::Agg(STR_AGG));
    (!is_param && is_string).then_some(l)
}

/// Where addresses flow in a function, found in one walk: per local, the whole locals assigned
/// its address, and those assigned a copy, cast or offset of its value; and which addresses and
/// values go somewhere else (a place that is not a whole local whose address is not taken, an
/// aggregate's or intrinsic's operand, a call that returns a pointer or through a function
/// pointer).
struct Flows {
    /// Per local: the whole locals assigned `&l` (or `&l.…`).
    addr: Vec<Vec<Local>>,
    /// Per local: the whole locals assigned a copy, cast or offset of its value.
    copies: Vec<Vec<Local>>,
    /// Per local: its address goes somewhere else.
    addr_escapes: Vec<bool>,
    /// Per local: its value goes somewhere else.
    value_escapes: Vec<bool>,
}

impl Flows {
    fn of(func: &Function, usage: &Usage) -> Flows {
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
                match rv {
                    Rvalue::AddrOf(q) => match whole {
                        true => f.addr[q.local.0 as usize].push(dest.local),
                        false => f.addr_escapes[q.local.0 as usize] = true,
                    },
                    Rvalue::Use(op) | Rvalue::Cast(op, _) | Rvalue::Unary(_, op) => {
                        if let Some(q) = local(op) {
                            match whole {
                                true => f.copies[q.0 as usize].push(dest.local),
                                false => f.value_escapes[q.0 as usize] = true,
                            }
                        }
                    }
                    Rvalue::Binary(_, x, y) => {
                        for q in [local(x), local(y)].into_iter().flatten() {
                            match whole {
                                true => f.copies[q.0 as usize].push(dest.local),
                                false => f.value_escapes[q.0 as usize] = true,
                            }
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
                let hands_back = dest
                    .as_ref()
                    .is_some_and(|d| matches!(place_ty(&[], func, d), Some(Ty::Ptr) | None));
                if hands_back || matches!(callee, Callee::Ptr { .. }) {
                    for q in args.iter().filter_map(local) {
                        f.value_escapes[q.0 as usize] = true;
                    }
                }
            }
        }
        f
    }

    /// Per local, whether it may hold a pointer to `l`: `&l` (or a part of it) and the copies,
    /// casts and offsets of such a pointer. `None` when the address may be kept somewhere else.
    fn pointers(&self, l: Local) -> Option<Vec<bool>> {
        if self.addr_escapes[l.0 as usize] {
            return None;
        }
        let mut ptr = vec![false; self.addr.len()];
        let mut work: Vec<Local> = self.addr[l.0 as usize].clone();
        while let Some(q) = work.pop() {
            if std::mem::replace(&mut ptr[q.0 as usize], true) {
                continue;
            }
            if self.value_escapes[q.0 as usize] {
                return None;
            }
            work.extend(self.copies[q.0 as usize].iter().copied());
        }
        Some(ptr)
    }
}

/// Whether a path from statement `si` of block `b` uses `l` before assigning the whole of it.
fn used_after(func: &Function, l: Local, ptr: &[bool], b: usize, si: usize) -> bool {
    let mut seen = vec![false; func.blocks.len()];
    let mut work: Vec<(usize, usize)> = vec![(b, si)];
    while let Some((b, start)) = work.pop() {
        let block = &func.blocks[b];
        let mut killed = false;
        for s in &block.stmts[start..] {
            if uses(s, l, ptr) {
                return true;
            }
            if let Stmt::Assign(dest, _) = s {
                if dest.local == l && dest.proj.is_empty() {
                    killed = true;
                    break;
                }
            }
        }
        if killed {
            continue;
        }
        let mut used = false;
        term_operands(&block.term, &mut |op| used |= reads(op, l, ptr));
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            if d.local == l && d.proj.is_empty() {
                continue;
            }
            used |= d.local == l || ptr[d.local.0 as usize];
        }
        if used {
            return true;
        }
        for next in successors(&block.term) {
            let n = next.0 as usize;
            if !std::mem::replace(&mut seen[n], true) {
                work.push((n, 0));
            }
        }
    }
    false
}

/// Whether `op` reads `l` (a part of it) or a pointer that may point to it.
fn reads(op: &Operand, l: Local, ptr: &[bool]) -> bool {
    matches!(op, Operand::Copy(p) if p.local == l || ptr[p.local.0 as usize])
}

/// Whether statement `s` uses `l`: reads it, takes its address, uses a pointer to it, or writes
/// a part of it through such a pointer. (A store of a part of `l` itself uses nothing.)
fn uses(s: &Stmt, l: Local, ptr: &[bool]) -> bool {
    let mut used = false;
    stmt_operands(s, &mut |op| used |= reads(op, l, ptr));
    match s {
        Stmt::Assign(dest, rv) => {
            used |= matches!(rv, Rvalue::AddrOf(p) if p.local == l);
            used |= ptr[dest.local.0 as usize] && !dest.proj.is_empty();
        }
        Stmt::MemCopy { .. } | Stmt::MemCopyDyn { .. } | Stmt::MemSet { .. } | Stmt::Nop => {}
    }
    used
}

#[cfg(test)]
#[path = "dropped_zeros_tests.rs"]
mod tests;
