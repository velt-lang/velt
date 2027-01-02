//! The drop glue of a counted object counts down in a few instructions, and frees in a function
//! of its own (`shared_exits`).
//!
//! The glue of a class (`_Gdrop_…(slot)`) reads the object's reference count. Where other
//! references are left it counts down and returns; where it was the last one it drops every
//! field and frees the object. The second part makes calls, so the function saves registers and
//! makes room on the stack for them, and LLVM does that on entry, before the count is tested:
//! an object that lives on (`map.get(k)` and the drop of what it gave, a field read into a
//! local) cost some 20 instructions a drop for the 6 that do the work.
//!
//! The arm that frees becomes a function `f$last(…)`, a clone of `f` that goes straight on to it,
//! and `f` calls it there as the last thing it does, which LLVM makes a jump. What is left of
//! `f` needs no saved registers. The clone reads the object again as `f` did: nothing happened
//! between the two. What is left is small enough for LLVM to copy to every call, which would save
//! the call too, but makes a large program 3% larger; as a call it leaves it smaller than before.
//!
//! A function qualifies when its entry block only computes (reads memory, writes none but its own
//! locals) and tests whether a word is 1, the other arm only counts that word down and returns
//! `()`, and the arm for 1 makes [`MIN_CALLS`] calls or more: a smaller glue is inlined whole.
//!
//! An object the cycle collector tracks keeps the number of its slot above its count, so its glue takes
//! 1 off and tests the bits of the count for 0. Its other arm stores the word and may make one call, for
//! an object in no set yet; that is the last thing it does too.

#[cfg(test)]
mod tests;

use rustc_hash::FxHashMap;
use velt_vir::vir::{
    BasicBlock, BinOp, BlockId, Callee, Const, FuncId, Function, Inline, Linkage, Local, Operand,
    Place, Program, Rvalue, Stmt, Terminator, Ty,
};

/// The fewest calls in the arm that frees for which it is split off.
const MIN_CALLS: usize = 3;

/// Split the arm that frees off every glue that qualifies; returns whether any function changed.
pub(crate) fn run(program: &mut Program) -> bool {
    let found: Vec<(usize, Split)> = (program.funcs.iter().enumerate())
        .filter_map(|(i, f)| Some((i, split(f)?)))
        .collect();
    if found.is_empty() {
        return false;
    }
    // A clone an earlier run made (the program optimized again) is called again.
    let by_name: FxHashMap<String, FuncId> = (program.funcs.iter().enumerate())
        .filter(|(_, g)| g.symbol.ends_with(LAST))
        .map(|(i, g)| (g.symbol.clone(), FuncId(i as u32)))
        .collect();
    for &(i, s) in &found {
        let name = format!("{}{LAST}", program.funcs[i].symbol);
        let last = match by_name.get(&name) {
            Some(&id) => id,
            None => clone_last(program, i, name, s.free),
        };
        call_last(&mut program.funcs[i], s, last);
    }
    true
}

/// What the symbol of the arm that frees ends with.
const LAST: &str = "$last";

/// The arms of a glue's test of the count.
#[derive(Clone, Copy)]
struct Split {
    /// Drops the fields and frees: the count was 1.
    free: BlockId,
    /// Counts down.
    down: BlockId,
}

/// The arms of `f`, when it is a glue to split (module docs).
fn split(f: &Function) -> Option<Split> {
    if f.ret != Ty::Unit
        || f.cold
        || f.is_poll
        || f.stops_unwind
        || f.inline != Inline::Default
        || f.symbol.ends_with(LAST)
        || f.blocks.is_empty()
    {
        return None;
    }
    // The test runs once, on entry.
    let back = (f.blocks.iter()).any(|b| crate::visit::successors(&b.term).contains(&BlockId(0)));
    if back {
        return None;
    }
    let entry = &f.blocks[0];
    let Terminator::Branch {
        cond: Operand::Copy(c),
        then,
        els,
    } = &entry.term
    else {
        return None;
    };
    // The entry only computes into locals of its own: the clone does the same again.
    let computes = |s: &Stmt| match s {
        Stmt::Assign(p, rv) => {
            p.proj.is_empty() && p.local.0 as usize >= f.params.len() && pure(rv)
        }
        Stmt::Nop => true,
        _ => false,
    };
    if !entry.stmts.iter().all(computes) {
        return None;
    }
    // `count = *at; one = eq count, 1`, each local given its value once in the block. Of a tracked object
    // `less = sub count, 1; left = bitand less, <the bits of the count>; one = eq left, 0`.
    let (op, count, tracked) = match value(entry, whole(c)?)? {
        Rvalue::Binary(op @ (BinOp::Eq | BinOp::Ne), Operand::Copy(n), one)
            if *one == Operand::Const(Const::int(1), Ty::U64) =>
        {
            (*op, whole(n)?, None)
        }
        Rvalue::Binary(op @ (BinOp::Eq | BinOp::Ne), Operand::Copy(left), zero)
            if *zero == Operand::Const(Const::int(0), Ty::U64) =>
        {
            let less = match value(entry, whole(left)?)? {
                Rvalue::Binary(BinOp::BitAnd, Operand::Copy(less), Operand::Const(..)) => {
                    whole(less)?
                }
                _ => return None,
            };
            match value(entry, less)? {
                Rvalue::Binary(BinOp::Sub, Operand::Copy(n), one)
                    if *one == Operand::Const(Const::int(1), Ty::U64) =>
                {
                    (*op, whole(n)?, Some(less))
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    let Rvalue::Use(Operand::Copy(at)) = value(entry, count)? else {
        return None;
    };
    if at.proj.is_empty() {
        return None;
    }
    let (free, down) = match op {
        BinOp::Eq => (*then, *els),
        _ => (*els, *then),
    };
    let goes_down = match tracked {
        Some(less) => stores_less(f, down, at, less),
        None => counts_down(f, down, at, count),
    };
    let fits = free != down && goes_down && calls(f, free) >= MIN_CALLS;
    fits.then_some(Split { free, down })
}

/// Does computing `rv` touch nothing and never stop the program (a division by zero does)?
fn pure(rv: &Rvalue) -> bool {
    match rv {
        Rvalue::Use(_) | Rvalue::Cast(..) | Rvalue::Unary(..) => true,
        Rvalue::Binary(op, ..) => matches!(
            op,
            BinOp::Eq | BinOp::Ne | BinOp::Add | BinOp::Sub | BinOp::PtrAdd | BinOp::BitAnd
        ),
        _ => false,
    }
}

/// The local that is the whole of place `p`.
fn whole(p: &Place) -> Option<Local> {
    p.proj.is_empty().then_some(p.local)
}

/// The one value block `b` assigns to local `l`.
fn value(b: &BasicBlock, l: Local) -> Option<&Rvalue> {
    let mut given = b.stmts.iter().filter_map(|s| match s {
        Stmt::Assign(p, rv) if p.local == l => Some(rv),
        _ => None,
    });
    let one = given.next()?;
    given.next().is_none().then_some(one)
}

/// Does block `b` of `f` only store `count - 1` at `at`, and return `()`?
fn counts_down(f: &Function, b: BlockId, at: &Place, count: Local) -> bool {
    let Some(block) = f.blocks.get(b.0 as usize) else {
        return false;
    };
    let mut stmts = block.stmts.iter().filter(|s| !matches!(s, Stmt::Nop));
    let less = |rv: &Rvalue| {
        matches!(rv, Rvalue::Binary(BinOp::Sub, Operand::Copy(n), Operand::Const(Const::ONE, Ty::U64))
            if whole(n) == Some(count))
    };
    let stored = match (stmts.next(), stmts.next(), stmts.next()) {
        // `t = count - 1; *at = t`
        (Some(Stmt::Assign(t, rv)), Some(Stmt::Assign(p, Rvalue::Use(Operand::Copy(v)))), None) => {
            whole(t).is_some() && less(rv) && v == t && p == at
        }
        (Some(Stmt::Assign(p, rv)), None, None) => less(rv) && p == at,
        _ => false,
    };
    let returns =
        |b: &BasicBlock| matches!(&b.term, Terminator::Return(Operand::Const(Const::Unit, _)));
    stored
        && match &block.term {
            Terminator::Goto(next) => (f.blocks.get(next.0 as usize))
                .is_some_and(|n| n.stmts.iter().all(|s| matches!(s, Stmt::Nop)) && returns(n)),
            _ => returns(block),
        }
}

/// Does block `b` of `f` first store `less` at `at`, and what follows make one call at most?
fn stores_less(f: &Function, b: BlockId, at: &Place, less: Local) -> bool {
    let Some(block) = f.blocks.get(b.0 as usize) else {
        return false;
    };
    let first = block.stmts.iter().find(|s| !matches!(s, Stmt::Nop));
    matches!(first, Some(Stmt::Assign(p, Rvalue::Use(Operand::Copy(v)))) if p == at && whole(v) == Some(less))
        && calls(f, b) <= 1
}

/// How many calls the blocks reached from `from` make.
fn calls(f: &Function, from: BlockId) -> usize {
    let mut seen = vec![false; f.blocks.len()];
    let mut work = vec![from];
    let mut n = 0;
    while let Some(b) = work.pop() {
        if std::mem::replace(&mut seen[b.0 as usize], true) {
            continue;
        }
        let term = &f.blocks[b.0 as usize].term;
        n += usize::from(matches!(term, Terminator::Call { .. }));
        work.extend(crate::visit::successors(term));
    }
    n
}

/// Function `f` of the program without its test, named `name`: its entry block goes on to `free`.
/// Not inlined: what `f` saves is this function's registers.
fn clone_last(program: &mut Program, f: usize, name: String, free: BlockId) -> FuncId {
    let mut g = program.funcs[f].clone();
    g.symbol = name;
    g.linkage = Linkage::Internal;
    g.inline = Inline::Never;
    g.blocks[0].term = Terminator::Goto(free);
    crate::simplify_cfg::run(&mut g);
    let id = FuncId(program.funcs.len() as u32);
    program.funcs.push(g);
    id
}

/// Make the arm of `f` that frees a call of `last` with `f`'s own arguments, and a return.
fn call_last(f: &mut Function, s: Split, last: FuncId) {
    f.inline = Inline::Never;
    let args = (0..f.params.len() as u32)
        .map(|i| Operand::Copy(Place::local(Local(i))))
        .collect();
    let at = f.term_loc(0);
    let ret = BlockId(f.blocks.len() as u32);
    let call = BlockId(ret.0 + 1);
    let unit = Operand::Const(Const::Unit, Ty::Unit);
    for term in [
        Terminator::Return(unit),
        Terminator::Call {
            callee: Callee::Func(last),
            args,
            dest: None,
            next: ret,
            unwind: None,
        },
    ] {
        f.blocks.push(BasicBlock {
            stmts: vec![],
            term,
        });
        if !f.locs.is_empty() {
            f.locs.push(vec![at]);
        }
    }
    if let Terminator::Branch { then, els, .. } = &mut f.blocks[0].term {
        for arm in [then, els] {
            if *arm != s.down {
                *arm = call;
            }
        }
    }
    crate::simplify_cfg::run(f);
}
