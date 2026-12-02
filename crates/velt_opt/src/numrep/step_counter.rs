//! Counters by one that no bound is known for (#4181): `n += 1` in loops whose trip counts are
//! not bounded below 2^53, so narrowing leaves `n` a double.
//!
//! A double that starts from a whole constant and only moves up by one is exact up to 2^53 and
//! then stays there (`2^53 + 1` rounds to `2^53`). An `i64` that counts the steps holds the same
//! value where it is converted as `min(n, 2^53)`, with no proof about the loops. Down by one is
//! the mirror image, with `max(n, -2^53)`. (The `i64` itself would wrap after 2^63 steps, which
//! no program takes.)
//!
//! LLVM turns a conditional `n += 1` of a double into a float addition and a select on every
//! iteration, a chain each iteration waits for; of an integer it is an addition of 0 or 1.
//!
//! The reads pay for it: each is a conversion and the clamp. So a counter is replaced only where
//! every read is outside the loops that step it, at a smaller loop depth than every step. Other
//! steps (`+ 2` is exact up to 2^54 for even numbers) and counters moved both ways (which lose
//! count at 2^53 only on the way up) stay doubles.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{
    BinOp, Const, Function, Local, LocalDecl, Operand, Place, Rvalue, Stmt, Terminator, Ty,
};

use super::fact::TWO_53;
use crate::invariant_reads::natural_loops;
use crate::locals::Usage;
use crate::map_probe::region::{predecessors, Dominators};
use crate::srclocs::{push_stmt, rewrite_stmts};
use crate::visit::{stmt_operands, stmt_operands_mut, term_operands, term_operands_mut};

/// Replace such counters of `func`; returns whether there was any.
pub(crate) fn run(func: &mut Function) -> bool {
    let counters = find(func);
    if !counters.is_empty() {
        replace(func, &counters);
    }
    !counters.is_empty()
}

/// A counter and how it is stepped.
struct Counter {
    local: Local,
    up: bool,
    /// The steps: the block and statement that assigns the counter, and the one that computes
    /// the sum when it goes through a temporary.
    steps: Vec<Step>,
}

#[derive(Clone, Copy)]
struct Step {
    block: usize,
    assign: usize,
    sum: Option<usize>,
}

/// A statement: its block and its index there.
type At = (usize, usize);

/// Per local, where a statement sets it (the last one).
type SetAt = Vec<Option<At>>;

fn is(op: &Operand, l: Local) -> bool {
    matches!(op, Operand::Copy(p) if p.local == l && p.proj.is_empty())
}

/// Whether `rv` is `l + 1` (`Some(true)`) or `l - 1` (`Some(false)`).
fn by_one(rv: &Rvalue, l: Local) -> Option<bool> {
    let one = |op: &Operand| match op {
        Operand::Const(Const::Float(x), Ty::F64) if x.abs() == 1.0 => Some(*x > 0.0),
        _ => None,
    };
    match rv {
        Rvalue::Binary(BinOp::Add, a, c) if is(a, l) => one(c),
        Rvalue::Binary(BinOp::Add, c, a) if is(a, l) => one(c),
        Rvalue::Binary(BinOp::Sub, a, c) if is(a, l) => one(c).map(|up| !up),
        _ => None,
    }
}

/// Whether `rv` is a whole constant the counter may start from (`-0` is none of an integer's).
fn start(rv: &Rvalue) -> Option<f64> {
    match rv {
        Rvalue::Use(Operand::Const(Const::Float(x), _)) => {
            let whole = x.fract() == 0.0 && x.abs() <= TWO_53;
            (whole && !(*x == 0.0 && x.is_sign_negative())).then_some(*x)
        }
        _ => None,
    }
}

/// The definition of `l` at `at` (block and statement), one of `defs`, as a step. A temporary it
/// goes through is set and read for it only, with the counter unchanged in between.
fn step(
    func: &Function,
    usage: &Usage,
    set_at: &SetAt,
    defs: &[At],
    at: At,
    l: Local,
) -> Option<(Step, bool)> {
    let (block, assign) = at;
    let stmts = &func.blocks[block].stmts;
    let Stmt::Assign(_, rv) = &stmts[assign] else {
        return None;
    };
    if let Some(up) = by_one(rv, l) {
        let sum = None;
        return Some((Step { block, assign, sum }, up));
    }
    let Rvalue::Use(Operand::Copy(t)) = rv else {
        return None;
    };
    let u = usage.get(t.local);
    let once = u.defs == 1 && u.partial_defs == 0 && u.reads == 1 && usage.is_register(t.local);
    if !t.proj.is_empty() || t.local == l || !once {
        return None;
    }
    let (_, sum) = set_at[t.local.0 as usize].filter(|&(b, s)| b == block && s < assign)?;
    // `defs` is in order: the counter's definition before this one.
    let before = defs.partition_point(|&d| d < at);
    if before > 0 && defs[before - 1] >= (block, sum) {
        return None;
    }
    let Stmt::Assign(_, rv) = &stmts[sum] else {
        return None;
    };
    let up = by_one(rv, l)?;
    let sum = Some(sum);
    Some((Step { block, assign, sum }, up))
}

fn find(func: &Function) -> Vec<Counter> {
    // Cheap first: the locals set to a constant and by a sum, whole, by statements only.
    let n = func.locals.len();
    let mut sums = vec![false; n];
    for b in &func.blocks {
        for s in &b.stmts {
            let Stmt::Assign(d, rv) = s else { continue };
            let double = func.locals[d.local.0 as usize].ty == Ty::F64 && d.proj.is_empty();
            let moves = matches!(
                rv,
                Rvalue::Binary(BinOp::Add | BinOp::Sub, ..) | Rvalue::Use(Operand::Copy(_))
            );
            sums[d.local.0 as usize] |= double && moves;
        }
    }
    if !sums.contains(&true) {
        return vec![];
    }
    let usage = Usage::of(func);
    let mut set_at: SetAt = vec![None; n];
    let mut defs: Vec<Option<Vec<At>>> = (0..n)
        .map(|i| {
            let l = Local(i as u32);
            let kept = sums[i] && i >= func.params.len() && usage.is_register(l);
            (kept && usage.get(l).defs > 1).then(Vec::new)
        })
        .collect();
    for (bi, b) in func.blocks.iter().enumerate() {
        for (si, s) in b.stmts.iter().enumerate() {
            if let Stmt::Assign(d, _) = s {
                set_at[d.local.0 as usize] = Some((bi, si));
                if let Some(v) = &mut defs[d.local.0 as usize] {
                    v.push((bi, si));
                }
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &b.term {
            defs[d.local.0 as usize] = None;
        }
    }
    let mut out = vec![];
    for (i, defs) in defs.iter().enumerate() {
        let Some(defs) = defs else { continue };
        out.extend(counter(func, &usage, &set_at, Local(i as u32), defs));
    }
    if !out.is_empty() {
        pays(func, &mut out);
    }
    out
}

/// `l` as a counter, if each of `defs`, its definitions, is a start or a step, all one way.
fn counter(
    func: &Function,
    usage: &Usage,
    set_at: &SetAt,
    l: Local,
    defs: &[At],
) -> Option<Counter> {
    let mut steps = vec![];
    let mut way = None;
    for &(b, s) in defs {
        let Stmt::Assign(d, rv) = &func.blocks[b].stmts[s] else {
            return None;
        };
        if !d.proj.is_empty() {
            return None;
        }
        if start(rv).is_some() {
            continue;
        }
        let (step, up) = step(func, usage, set_at, defs, (b, s), l)?;
        if *way.get_or_insert(up) != up {
            return None;
        }
        steps.push(step);
    }
    let local = l;
    Some(Counter {
        local,
        up: way?,
        steps,
    })
}

/// Keeps the counters whose every read is at a smaller loop depth than every step.
fn pays(func: &Function, counters: &mut Vec<Counter>) {
    let preds = predecessors(func);
    let doms = Dominators::new(func, &preds);
    let Some(loops) = natural_loops(func, &preds, &doms) else {
        counters.clear();
        return;
    };
    let mut depth = vec![0u32; func.blocks.len()];
    for lp in &loops {
        for (d, _) in depth.iter_mut().zip(&lp.body).filter(|(_, &inside)| inside) {
            *d += 1;
        }
    }
    let of = by_local(func, counters);
    // The statements that read a counter to step it.
    let steps: FxHashSet<At> = (counters.iter().flat_map(|c| &c.steps))
        .map(|s| (s.block, s.sum.unwrap_or(s.assign)))
        .collect();
    let mut read: Vec<Option<u32>> = vec![None; counters.len()];
    for (bi, b) in func.blocks.iter().enumerate() {
        let mut note = |op: &Operand, at: Option<usize>| {
            let Operand::Copy(p) = op else { return };
            let Some(k) = of[p.local.0 as usize] else {
                return;
            };
            if !at.is_some_and(|si| steps.contains(&(bi, si))) {
                read[k] = read[k].max(Some(depth[bi]));
            }
        };
        for (si, s) in b.stmts.iter().enumerate() {
            stmt_operands(s, &mut |op| note(op, Some(si)));
        }
        term_operands(&b.term, &mut |op| note(op, None));
    }
    let pays = |(c, read): (Counter, Option<u32>)| {
        let least = c.steps.iter().map(|s| depth[s.block]).min().unwrap_or(0);
        read.is_none_or(|r| r < least).then_some(c)
    };
    let counted = std::mem::take(counters).into_iter().zip(read);
    *counters = counted.filter_map(pays).collect();
}

/// Per local, its index in `counters`.
fn by_local(func: &Function, counters: &[Counter]) -> Vec<Option<usize>> {
    let mut of = vec![None; func.locals.len()];
    for (k, c) in counters.iter().enumerate() {
        of[c.local.0 as usize] = Some(k);
    }
    of
}

/// A counter's `i64` and its direction.
#[derive(Clone, Copy)]
struct Twin {
    local: Local,
    up: bool,
}

fn replace(func: &mut Function, counters: &[Counter]) {
    let mut twins: Vec<Option<Twin>> = vec![None; func.locals.len()];
    for c in counters {
        let local = Local(func.locals.len() as u32);
        twins[c.local.0 as usize] = Some(Twin { local, up: c.up });
        // The twin holds the variable from now on (debuggers read its type).
        let decl = &mut func.locals[c.local.0 as usize];
        let (name, debug) = (decl.name.clone(), decl.debug.take());
        func.locals.push(LocalDecl {
            debug,
            ..LocalDecl::new(Ty::I64, name)
        });
    }
    let sums: FxHashSet<At> = (counters.iter().flat_map(|c| &c.steps))
        .filter_map(|s| Some((s.block, s.sum?)))
        .collect();
    let twin_of = |l: Local| twins.get(l.0 as usize).copied().flatten();
    let mut temps = vec![];
    for bi in 0..func.blocks.len() {
        let base = func.locals.len();
        let mut si = 0;
        rewrite_stmts(func, bi, |mut s, out| {
            let at = si;
            si += 1;
            if sums.contains(&(bi, at)) {
                return;
            }
            if let Stmt::Assign(d, rv) = &s {
                if let Some(twin) = twin_of(d.local) {
                    let rv = match start(rv) {
                        Some(x) => Rvalue::Use(int(x as i64)),
                        None => {
                            let op = if twin.up { BinOp::Add } else { BinOp::Sub };
                            Rvalue::Binary(op, Operand::Copy(Place::local(twin.local)), int(1))
                        }
                    };
                    out.push(Stmt::Assign(Place::local(twin.local), rv));
                    return;
                }
            }
            let mut reads = Reads::default();
            stmt_operands_mut(&mut s, &mut |op| {
                reads.rewrite(&twin_of, op, base, &mut temps, out)
            });
            out.push(s);
        });
        let mut before = vec![];
        let mut reads = Reads::default();
        term_operands_mut(&mut func.blocks[bi].term, &mut |op| {
            reads.rewrite(&twin_of, op, base, &mut temps, &mut before)
        });
        for s in before {
            push_stmt(func, bi, s, None);
        }
        let new = temps.drain(..).map(|ty| LocalDecl::new(ty, None));
        func.locals.extend(new);
    }
}

/// The counters one statement or terminator reads, with the double read for each.
#[derive(Default)]
struct Reads(FxHashMap<Local, Local>);

impl Reads {
    /// Has `op` read the double its counter's twin counts, computed by statements pushed to `out`
    /// the first time.
    fn rewrite(
        &mut self,
        twin_of: &impl Fn(Local) -> Option<Twin>,
        op: &mut Operand,
        base: usize,
        temps: &mut Vec<Ty>,
        out: &mut Vec<Stmt>,
    ) {
        let Operand::Copy(p) = op else { return };
        if let Some(twin) = twin_of(p.local) {
            let value = (self.0.entry(twin.local))
                .or_insert_with(|| read(twin.up, twin.local, base, temps, out));
            *op = Operand::Copy(Place::local(*value));
        }
    }
}

fn int(v: i64) -> Operand {
    Operand::Const(Const::Int(v as i128), Ty::I64)
}

/// The double `twin` counts: `min(twin, 2^53)` (`max(twin, -2^53)` down), computed into new
/// locals, whose types are added to `temps` (the first is `base`), by statements pushed to
/// `out`. Without a branch: `over = twin - 2^53`, `twin - over * (twin > 2^53)`.
fn read(up: bool, twin: Local, base: usize, temps: &mut Vec<Ty>, out: &mut Vec<Stmt>) -> Local {
    let mut temp = |ty: Ty, rv: Rvalue| {
        temps.push(ty);
        let t = Local((base + temps.len() - 1) as u32);
        out.push(Stmt::Assign(Place::local(t), rv));
        t
    };
    let copy = |l: Local| Operand::Copy(Place::local(l));
    let (past, end) = match up {
        true => (BinOp::Gt, TWO_53 as i64),
        false => (BinOp::Lt, -(TWO_53 as i64)),
    };
    let bin = |op: BinOp, a: Operand, b: Operand| Rvalue::Binary(op, a, b);
    let is_past = temp(Ty::Bool, bin(past, copy(twin), int(end)));
    let past = temp(Ty::I64, Rvalue::Cast(copy(is_past), Ty::I64));
    let by = temp(Ty::I64, bin(BinOp::Sub, copy(twin), int(end)));
    let over = temp(Ty::I64, bin(BinOp::Mul, copy(by), copy(past)));
    let held = temp(Ty::I64, bin(BinOp::Sub, copy(twin), copy(over)));
    temp(Ty::F64, Rvalue::Cast(copy(held), Ty::F64))
}

#[cfg(test)]
#[path = "step_counter_tests.rs"]
mod tests;
