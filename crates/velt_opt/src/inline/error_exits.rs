//! What a function costs apart from its way out with an error. A function that may throw returns
//! a `Result`, and each call of another one adds the same few statements to it: the callee's error
//! made its own, the tag set, the values it holds dropped. They run once in a program's life or
//! never, and in a program whose calls through `any` may throw nearly every function has them:
//! counted, they took a method of one line (`f32x4.fits` where an array may be a view, 36 without them, 47 with) past the size
//! that is inlined, and a program that computes with it ran 15% more instructions.

use velt_vir::vir::{
    AggId, AggLayout, BasicBlock, BlockId, Callee, Const, Function, Operand, Place, Program, Proj,
    Rvalue, Stmt, Terminator, Ty,
};

use crate::error_returns::{FAILED, RETURNED, TAKEN};
use crate::visit::successors;

/// How the names of the aggregates start that hold a throwing function's result (`Result<T, E>`,
/// velt_vir). A program's own types are named with their module's path.
const RESULT: &str = "Result<";

/// How the symbols start of the glue that reports an error as uncaught and ends the process
/// (velt_vir `Glue::Uncaught`): what a function does with a callee's error that it can't throw.
const REPORT: &str = "_Guncaught";

/// `func`'s [`super::cost`] without the blocks that only lead out of it with a callee's error, the
/// tests that lead there (the callee's tag read and compared) and the tags set where there is none:
/// about as if what it calls didn't throw. The errors it makes itself count whole: a check that
/// throws five texts is no small function, and copied to every call it tripled a program.
pub(crate) fn cost_without_errors(program: &Program, func: &Function) -> u64 {
    let stmts = |b: &BasicBlock| {
        let real = b.stmts.iter().filter(|s| !matches!(s, Stmt::Nop));
        real.count() as u64
    };
    let Some(errors) = error_blocks(program, func).map(|e| of_callees(program, func, &e)) else {
        return super::cost(func);
    };
    let to_error = |t: &BlockId| errors.get(t.0 as usize) == Some(&true);
    let of_tag = |s: &&Stmt| match s {
        Stmt::Assign(_, Rvalue::Use(Operand::Copy(from))) => is_result_tag(program, func, from),
        Stmt::Assign(to, Rvalue::Use(Operand::Const(..))) => {
            is_result_tag(program, func, to)
                || to.proj.is_empty() && named(func, to, &[RETURNED, TAKEN])
        }
        _ => false,
    };
    let mut cost = 0;
    for (b, _) in func.blocks.iter().zip(&errors).filter(|(_, e)| !**e) {
        let tags = b.stmts.iter().filter(of_tag).count() as u64;
        let (own, passes) = match &b.term {
            // The comparison with 0 goes with the test.
            Terminator::Branch { then, els, .. } if to_error(then) || to_error(els) => {
                (stmts(b).saturating_sub(tags + 1), true)
            }
            // A callee's tag handed on, where the callee was inlined.
            Terminator::Goto(_) => (stmts(b) - tags, tags > 0),
            _ => (stmts(b) - tags, false),
        };
        // A block that does nothing else would not be there.
        cost += own + u64::from(own > 0 || !passes);
    }
    cost
}

/// Of the blocks `errors` ([`error_blocks`]), those a callee's error gets to: on from a branch
/// that tested its tag.
fn of_callees(program: &Program, func: &Function, errors: &[bool]) -> Vec<bool> {
    let tag = |o: &Operand| {
        matches!(o, Operand::Copy(p)
            if is_result_tag(program, func, p) || named(func, p, &[TAKEN, FAILED]))
    };
    let reads_tag = |s: &Stmt| match s {
        Stmt::Assign(_, Rvalue::Use(o) | Rvalue::Cast(o, _)) => tag(o),
        Stmt::Assign(_, Rvalue::Binary(_, a, b)) => tag(a) || tag(b),
        _ => false,
    };
    let mut reached = vec![false; errors.len()];
    let mut work: Vec<BlockId> = (func.blocks.iter())
        .filter(|b| matches!(b.term, Terminator::Branch { .. }) && b.stmts.iter().any(reads_tag))
        .flat_map(|b| successors(&b.term))
        .collect();
    while let Some(b) = work.pop() {
        let i = b.0 as usize;
        if errors.get(i) == Some(&true) && !reached[i] {
            reached[i] = true;
            work.extend(successors(&func.blocks[i].term));
        }
    }
    reached
}

/// Whether every way through `func` ends in an error (`anyTagUnsupported`, a check's refusal): its
/// calls are as cold as those of a function that never returns, and it is no more inlined.
pub(crate) fn only_throws(program: &Program, func: &Function) -> bool {
    error_blocks(program, func).is_some_and(|e| e.first() == Some(&true))
}

/// Per block, whether every way on from it makes `func`'s result an error, or one of a callee's
/// inlined into it, or reports the error as uncaught. `None` where no block does.
fn error_blocks(program: &Program, func: &Function) -> Option<Vec<bool>> {
    let throws = |s: &Stmt| match s {
        Stmt::Assign(to, Rvalue::Use(Operand::Const(Const::Int(tag), _))) => {
            *tag != 0 && is_result_tag(program, func, to)
        }
        // The error of a function that returns it (`error_returns`).
        Stmt::Assign(to, Rvalue::Use(Operand::Copy(_)) | Rvalue::Cast(..)) => {
            to.proj.is_empty() && named(func, to, &[RETURNED, TAKEN])
        }
        _ => false,
    };
    let reports = |t: &Terminator| match t {
        Terminator::Call {
            callee: Callee::Func(f),
            ..
        } => (program.funcs.get(f.0 as usize)).is_some_and(|g| g.symbol.starts_with(REPORT)),
        _ => false,
    };
    let mut errors: Vec<bool> = (func.blocks.iter())
        .map(|b| reports(&b.term) || b.stmts.iter().any(throws))
        .collect();
    if !errors.contains(&true) {
        return None;
    }
    // The blocks before them that go nowhere else: the location noted, what is held dropped. The
    // way on from a call is its normal one.
    loop {
        let mut grew = false;
        for (i, b) in func.blocks.iter().enumerate().rev() {
            let to = |t: &BlockId| errors.get(t.0 as usize) == Some(&true);
            let leads = match &b.term {
                Terminator::Goto(t) | Terminator::Call { next: t, .. } => to(t),
                Terminator::Branch { then, els, .. } => to(then) && to(els),
                Terminator::Switch { cases, default, .. } => {
                    to(default) && cases.iter().all(|(_, t)| to(t))
                }
                Terminator::Return(_) | Terminator::Unreachable => false,
            };
            if leads && !errors[i] {
                errors[i] = true;
                grew = true;
            }
        }
        if !grew {
            return Some(errors);
        }
    }
}

/// Whether `place` is of a local with one of `names`.
fn named(func: &Function, place: &Place, names: &[&str]) -> bool {
    let name = |l: &velt_vir::vir::LocalDecl| l.name.as_deref().is_some_and(|n| names.contains(&n));
    func.locals.get(place.local.0 as usize).is_some_and(name)
}

/// Whether `place` is the tag of a throwing function's result.
fn is_result_tag(program: &Program, func: &Function, place: &Place) -> bool {
    let Some((Proj::Field(0), before)) = place.proj.split_last() else {
        return false;
    };
    let agg = match before.last() {
        Some(Proj::Cast(a) | Proj::Deref(Ty::Agg(a))) => *a,
        None => match func.locals.get(place.local.0 as usize).map(|l| &l.ty) {
            Some(Ty::Agg(a)) => *a,
            _ => return false,
        },
        _ => return false,
    };
    is_result(&program.aggs, agg)
}

/// Is `agg` what a throwing function gives: a tag, 0 or 1, and the value or the error?
pub(crate) fn is_result(aggs: &[AggLayout], agg: AggId) -> bool {
    (aggs.get(agg.0 as usize)).is_some_and(|a| a.name.starts_with(RESULT))
}
