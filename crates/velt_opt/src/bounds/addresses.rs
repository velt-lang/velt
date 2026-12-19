//! Where the addresses of a function's locals go, for the fields of headers held in locals
//! (`transfer::Cx`): a local whose address is only ever in pointer locals that hold nothing else,
//! read and written through, or given to an append (`Cx::grow`), is changed by nothing else. No
//! other call has its address, and a store through another pointer cannot reach it. A store
//! through a pointer known to hold its address writes the field it names.

use velt_vir::vir::{Callee, Function, Operand, Rvalue, Stmt, Terminator, Ty};

/// What a pointer local holds, as far as the analysis knows.
#[derive(Clone, Copy, PartialEq)]
enum Holds {
    /// Never assigned (yet, in the fixpoint).
    Nothing,
    /// The address of this local, the whole of it, at every assignment.
    Address(u32),
    /// Anything else.
    Other,
}

/// Per local: the local whose address it holds at every assignment (`p = &xs`, `q = p`), and
/// per local: whether its address goes anywhere else (escapes). `appends` is per function of the
/// program: whether it is an append, whose calls only grow the header given.
pub(super) fn local_addresses(func: &Function, appends: &[bool]) -> (Vec<Option<u32>>, Vec<bool>) {
    let n = func.locals.len();
    let mut holds = vec![Holds::Nothing; n];
    // A param holds what the caller gave, a call's destination what the callee returned.
    for h in holds.iter_mut().take(func.params.len()) {
        *h = Holds::Other;
    }
    for b in &func.blocks {
        if let Terminator::Call { dest: Some(d), .. } = &b.term {
            holds[d.local.0 as usize] = Holds::Other;
        }
        // A pointer local whose own address is taken may be written, and read, through memory:
        // what it holds goes where the analysis does not see.
        for s in &b.stmts {
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                holds[p.local.0 as usize] = Holds::Other;
            }
        }
    }
    let join = |a: Holds, b: Holds| match (a, b) {
        (Holds::Nothing, x) | (x, Holds::Nothing) => x,
        (Holds::Address(x), Holds::Address(y)) if x == y => a,
        _ => Holds::Other,
    };
    // Each round only moves a local from `Nothing` to `Address` to `Other`: at most two per local.
    for _ in 0..=2 * n {
        let mut changed = false;
        for s in func.blocks.iter().flat_map(|b| &b.stmts) {
            let Stmt::Assign(pl, rv) = s else { continue };
            if !pl.proj.is_empty() {
                continue;
            }
            let v = pl.local.0 as usize;
            let new = match rv {
                Rvalue::AddrOf(p) if p.proj.is_empty() => Holds::Address(p.local.0),
                Rvalue::Use(Operand::Copy(r)) if r.proj.is_empty() => holds[r.local.0 as usize],
                _ => Holds::Other,
            };
            let joined = join(holds[v], new);
            if joined != holds[v] {
                holds[v] = joined;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let addr_of: Vec<Option<u32>> = (holds.iter().enumerate())
        .map(|(i, h)| match h {
            Holds::Address(l) if func.locals[i].ty == Ty::Ptr => Some(*l),
            _ => None,
        })
        .collect();
    let mut escaped = vec![false; n];
    // An operand that is a pointer local holding an address, used anywhere but the places
    // allowed below: the address goes there.
    let escape = |escaped: &mut Vec<bool>, op: &Operand| {
        if let Operand::Copy(r) = op {
            if r.proj.is_empty() {
                if let Some(l) = addr_of[r.local.0 as usize] {
                    escaped[l as usize] = true;
                }
            }
        }
    };
    for b in &func.blocks {
        for s in &b.stmts {
            match s {
                Stmt::Assign(pl, Rvalue::AddrOf(p)) => {
                    let into = pl
                        .proj
                        .is_empty()
                        .then(|| addr_of[pl.local.0 as usize])
                        .flatten();
                    if !p.proj.is_empty() || into != Some(p.local.0) {
                        escaped[p.local.0 as usize] = true;
                    }
                }
                Stmt::Assign(pl, Rvalue::Use(op @ Operand::Copy(r))) if r.proj.is_empty() => {
                    let into = pl
                        .proj
                        .is_empty()
                        .then(|| addr_of[pl.local.0 as usize])
                        .flatten();
                    if into.is_none() || into != addr_of[r.local.0 as usize] {
                        escape(&mut escaped, op);
                    }
                }
                _ => crate::visit::stmt_operands(s, &mut |op| escape(&mut escaped, op)),
            }
        }
        match &b.term {
            Terminator::Call {
                callee: Callee::Func(f),
                args,
                dest: None,
                ..
            } if appends.get(f.0 as usize) == Some(&true) => {
                // An append's header (its first argument): it only grows it (`Cx::grow`). The
                // value appended is stored: an address there escapes.
                for op in args.iter().skip(1) {
                    escape(&mut escaped, op);
                }
            }
            t => crate::visit::term_operands(t, &mut |op| escape(&mut escaped, op)),
        }
    }
    (addr_of, escaped)
}
