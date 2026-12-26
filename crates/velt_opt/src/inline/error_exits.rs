//! What a function costs apart from its way out with an error. A function that may throw returns
//! a `Result`, and each call of another one adds the same few statements to it: the callee's error
//! made its own, the tag set, the values it holds dropped. They run once in a program's life or
//! never, and in a program whose calls through `any` may throw nearly every function has them:
//! counted, they took a method of one line (`f32x4.fits` where an array may be a view, 36 without them, 47 with) past the size
//! that is inlined, and a program that computes with it ran 15% more instructions.

use velt_vir::vir::{
    AggLayout, Const, Function, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

/// How the names of the aggregates start that hold a throwing function's result (`Result<T, E>`,
/// velt_vir). A program's own types are named with their module's path.
const RESULT: &str = "Result<";

/// `func`'s [`super::cost`] without the blocks that only lead out of it with an error, the tests
/// that lead there (a callee's tag read and compared) and the tag of its own result set: as if
/// neither it nor what it calls threw.
pub(crate) fn cost_without_errors(aggs: &[AggLayout], func: &Function) -> u64 {
    let size = |b: &velt_vir::vir::BasicBlock| {
        1 + b.stmts.iter().filter(|s| !matches!(s, Stmt::Nop)).count() as u64
    };
    let all: u64 = func.blocks.iter().map(size).sum();
    let Some(errors) = error_blocks(aggs, func) else {
        return all;
    };
    let mut ways = 0;
    for (b, error) in func.blocks.iter().zip(&errors) {
        if *error {
            ways += size(b);
            continue;
        }
        let of_tags = |s: &&Stmt| match s {
            Stmt::Assign(_, Rvalue::Use(Operand::Copy(from))) => is_result_tag(aggs, func, from),
            Stmt::Assign(to, Rvalue::Use(Operand::Const(..))) => is_result_tag(aggs, func, to),
            _ => false,
        };
        ways += b.stmts.iter().filter(of_tags).count() as u64;
        if let Terminator::Branch { then, els, .. } = &b.term {
            let to = |t: &velt_vir::vir::BlockId| errors.get(t.0 as usize) == Some(&true);
            // The comparison.
            ways += u64::from(!b.stmts.is_empty() && (to(then) || to(els)));
        }
    }
    all.saturating_sub(ways)
}

/// Per block, whether every way on from it makes `func`'s result an error or one of a callee's
/// inlined into it. `None` where no block does.
fn error_blocks(aggs: &[AggLayout], func: &Function) -> Option<Vec<bool>> {
    let throws = |s: &Stmt| match s {
        Stmt::Assign(to, Rvalue::Use(Operand::Const(Const::Int(tag), _))) => {
            *tag != 0 && is_result_tag(aggs, func, to)
        }
        _ => false,
    };
    let mut errors: Vec<bool> = (func.blocks.iter())
        .map(|b| b.stmts.iter().any(throws))
        .collect();
    if !errors.contains(&true) {
        return None;
    }
    // The blocks before them that go nowhere else: the location noted, what is held dropped. The
    // way on from a call is its normal one.
    loop {
        let mut grew = false;
        for (i, b) in func.blocks.iter().enumerate().rev() {
            let to = |t: &velt_vir::vir::BlockId| errors.get(t.0 as usize) == Some(&true);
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

/// Whether `place` is the tag of a throwing function's result.
fn is_result_tag(aggs: &[AggLayout], func: &Function, place: &Place) -> bool {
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
    (aggs.get(agg.0 as usize)).is_some_and(|a| a.name.starts_with(RESULT))
}
