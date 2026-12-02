//! What a function's calls through pointers say about the passes worth running on it.

use velt_vir::vir::{Callee, Const, Function, Operand, Rvalue, Stmt, Terminator};

/// Whether `func` calls through a pointer.
pub(crate) fn any(func: &Function) -> bool {
    (func.blocks.iter()).any(|b| {
        matches!(
            &b.term,
            Terminator::Call {
                callee: Callee::Ptr { .. },
                ..
            }
        )
    })
}

/// Whether `func` calls through a local that is assigned a function (or a copy of such a local),
/// as after `sroa` split a function value.
pub(crate) fn of_known_function(func: &Function) -> bool {
    let mut known = vec![false; func.locals.len()];
    let stmts = || func.blocks.iter().flat_map(|b| &b.stmts);
    for s in stmts() {
        if let Stmt::Assign(p, Rvalue::Use(Operand::Const(Const::Func(_), _))) = s {
            known[p.local.0 as usize] |= p.proj.is_empty();
        }
    }
    for s in stmts() {
        if let Stmt::Assign(p, Rvalue::Use(Operand::Copy(q))) = s {
            let whole = p.proj.is_empty() && q.proj.is_empty();
            known[p.local.0 as usize] |= whole && known[q.local.0 as usize];
        }
    }
    func.blocks.iter().any(|b| match &b.term {
        Terminator::Call {
            callee:
                Callee::Ptr {
                    target: Operand::Copy(p),
                    ..
                },
            ..
        } => known[p.local.0 as usize],
        _ => false,
    })
}
