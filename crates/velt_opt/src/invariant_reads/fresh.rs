//! Objects a function allocates and keeps to itself: what an append to one may change.
//!
//! An append writes the header it is given (and the elements). When every value the header's
//! pointer local may hold is the address of an object this function allocated (`velt_heap_alloc`),
//! a pointer into one, or null, and no such address ever leaves the function's locals (it is
//! never stored into memory, returned, or passed to a call but an append's header argument and
//! `velt_heap_free`), then no read through any other local reaches that object: a read whose
//! chain starts elsewhere (a typed array's buffer behind a parameter) reads the same after the
//! append. `front::reread_after` then makes again only the reads that start at such a local
//! (`prev` and `curr` of a DP swapped each row, boxed because they are reassigned).

use velt_vir::vir::{BinOp, Callee, Function, Local, Operand, Rvalue, Stmt, Terminator};

use super::Kinds;
use crate::visit::{stmt_operands, term_operands};

/// Per local of `func`: whether it is one of the locals the objects behind `header` pass through,
/// when all of them are this function's own (module doc); `None` when one may be some other.
pub(super) fn group(kinds: &Kinds, func: &Function, header: Local) -> Option<Vec<bool>> {
    let n = func.locals.len();
    let mut g = vec![false; n];
    *g.get_mut(header.0 as usize)? = true;
    // A member's value is a member's (a copy, an offset, a cast), null, or an allocation; a
    // local that takes a member's value is a member.
    loop {
        let mut changed = false;
        for block in &func.blocks {
            for s in &block.stmts {
                let Stmt::Assign(pl, rv) = s else { continue };
                if !pl.proj.is_empty() {
                    continue;
                }
                let l = pl.local.0 as usize;
                let from = carried(rv);
                if from.is_some_and(|m| g[m.0 as usize]) && !g[l] {
                    g[l] = true;
                    changed = true;
                }
                if g[l] {
                    match (from, rv) {
                        (Some(m), _) if !g[m.0 as usize] => {
                            g[m.0 as usize] = true;
                            changed = true;
                        }
                        (Some(_), _) | (None, Rvalue::Use(Operand::Const(..))) => {}
                        _ => return None,
                    }
                }
            }
            if let Terminator::Call {
                callee,
                dest: Some(d),
                ..
            } = &block.term
            {
                let allocates = matches!(callee, Callee::Extern(e) if Some(*e) == kinds.alloc);
                if g[d.local.0 as usize] && !(d.proj.is_empty() && allocates) {
                    return None;
                }
            }
        }
        if !changed {
            break;
        }
    }
    if g[..func.params.len().min(n)].contains(&true) {
        return None;
    }
    // Where a member's value is used as a value (not followed): only into another member, in a
    // comparison, or as an append's header or a free's argument.
    let member =
        |op: &Operand| matches!(op, Operand::Copy(p) if p.proj.is_empty() && g[p.local.0 as usize]);
    for block in &func.blocks {
        for s in &block.stmts {
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                if g[p.local.0 as usize] {
                    return None;
                }
            }
            let mut uses = 0;
            stmt_operands(s, &mut |op| uses += usize::from(member(op)));
            if uses == 0 {
                continue;
            }
            let fine = match s {
                Stmt::Assign(pl, rv) if pl.proj.is_empty() => {
                    carried(rv).is_some_and(|_| g[pl.local.0 as usize]) || compares(rv)
                }
                _ => false,
            };
            if !fine {
                return None;
            }
        }
        match &block.term {
            Terminator::Call { callee, args, .. } => {
                let frees = matches!(callee, Callee::Extern(e) if Some(*e) == kinds.free);
                let appends = kinds.appends(callee);
                for (i, a) in args.iter().enumerate() {
                    if member(a) && !(frees || (appends && i == 0)) {
                        return None;
                    }
                }
            }
            term => {
                let mut uses = 0;
                term_operands(term, &mut |op| uses += usize::from(member(op)));
                if uses > 0 {
                    return None;
                }
            }
        }
    }
    Some(g)
}

/// The local whose value `rv` passes on unchanged as an address: a copy, a cast, or a constant
/// offset from it.
fn carried(rv: &Rvalue) -> Option<Local> {
    match rv {
        Rvalue::Use(Operand::Copy(m))
        | Rvalue::Cast(Operand::Copy(m), _)
        | Rvalue::Binary(BinOp::PtrAdd, Operand::Copy(m), Operand::Const(..))
            if m.proj.is_empty() =>
        {
            Some(m.local)
        }
        _ => None,
    }
}

/// Whether `rv` compares two values (a null test of a pointer).
fn compares(rv: &Rvalue) -> bool {
    matches!(
        rv,
        Rvalue::Binary(
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
            ..
        )
    )
}
