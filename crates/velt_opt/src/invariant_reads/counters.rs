//! Whether every test in a loop is a counter's, so that none of them narrows a pointer the loop
//! reads through (the module doc's "no test of the loop narrows a type").

use std::collections::{HashMap, HashSet};

use velt_vir::vir::{
    AggId, AggLayout, BinOp, Function, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty, UnOp,
};

use super::Loop;
use crate::locals::{place_ty, Usage};
use crate::visit::{rvalue_operands, term_operands};

/// Whether every `Branch` and `Switch` in `lp` tests a counter: a branch on a constant, or on
/// a comparison of two numbers (perhaps negated or copied) one of which is a local that changes
/// from one iteration to the next, or a switch on such a local. The comparison is made in the
/// branch's block, or kept in a local that is assigned nowhere else in the function, in a block
/// of the loop (`const right = key > k`, tested twice): then the branch tests that comparison,
/// whichever block it is in.
///
/// A value changes from one iteration to the next when it depends, through the assignments in
/// the loop, on a local whose value the loop computes from itself (`i = i + 1`). A type test
/// (`instanceof`, a union's tag, the result of one kept in a local) compares a value the loop
/// does not compute from itself with a constant, or joins tests (a `bool`), so it is not one.
///
/// `header`: tests of an array header's own words count too ([`of_header`]), for the reads of
/// headers alone (the module doc's "a test of a header").
pub(super) fn counted(
    aggs: &[AggLayout],
    func: &Function,
    usage: &Usage,
    lp: &Loop,
    header: Option<AggId>,
) -> bool {
    let kept = kept(func, usage, lp);
    let changing = changing(func, lp);
    let changes = |op: &Operand| match op {
        Operand::Copy(p) if p.proj.is_empty() => changing.contains(&p.local.0),
        _ => false,
    };
    let number = |op: &Operand| {
        let ty = match op {
            Operand::Copy(p) => place_ty(aggs, func, p),
            Operand::Const(_, ty) => Some(*ty),
        };
        ty.is_some_and(|t| t.is_scalar() && !matches!(t, Ty::Bool | Ty::Ptr | Ty::V128))
    };
    func.blocks.iter().enumerate().all(|(bi, block)| {
        if !lp.body[bi] {
            return true;
        }
        match &block.term {
            Terminator::Branch { cond, .. }
                if header.is_some_and(|h| of_header(func, usage, lp, h, cond, 0)) =>
            {
                true
            }
            Terminator::Branch { cond, .. } => {
                // Follow the condition back through its block: copies and negations of a
                // constant or of a comparison made there.
                let (mut cond, mut upto) = (cond, block.stmts.len());
                let mut block = block;
                // Each step goes up its block, or to a kept `bool`'s statement: a walk that
                // reaches more of those than there are has gone round a cycle (`g = !g` with
                // `g` assigned nowhere else, which only VIR reading `g` before assigning it
                // has), and finds no counter.
                let mut jumps = 0;
                loop {
                    let c = match cond {
                        Operand::Const(..) => break true,
                        Operand::Copy(c) if c.proj.is_empty() => c,
                        Operand::Copy(_) => break false,
                    };
                    let here = block.stmts[..upto]
                        .iter()
                        .rposition(|s| matches!(s, Stmt::Assign(d, _) if d.local == c.local));
                    let k = match (here, kept.get(&c.local.0)) {
                        (Some(k), _) => k,
                        (None, Some(&(b, k))) => {
                            jumps += 1;
                            if jumps > kept.len() {
                                break false;
                            }
                            block = &func.blocks[b];
                            k
                        }
                        (None, None) => break false,
                    };
                    let Stmt::Assign(d, rv) = &block.stmts[k] else {
                        unreachable!("ICE: rposition found an assignment");
                    };
                    if !d.proj.is_empty() {
                        break false;
                    }
                    match rv {
                        Rvalue::Use(o) | Rvalue::Unary(UnOp::Not, o) => (cond, upto) = (o, k),
                        Rvalue::Binary(op, a, b) => {
                            break matches!(
                                op,
                                BinOp::Eq
                                    | BinOp::Ne
                                    | BinOp::Lt
                                    | BinOp::Le
                                    | BinOp::Gt
                                    | BinOp::Ge
                            ) && number(a)
                                && number(b)
                                && (changes(a) || changes(b));
                        }
                        _ => break false,
                    }
                }
            }
            Terminator::Switch { value, .. } => changes(value) && number(value),
            Terminator::Goto(_)
            | Terminator::Call { .. }
            | Terminator::Return(_)
            | Terminator::Unreachable => true,
        }
    })
}

/// Is `op` computed from constants and the words of array headers alone, in the loop: a length
/// compared with 0, the bit of the data pointer that a view has? Through locals assigned once in
/// the function, as [`kept`]'s are.
fn of_header(
    func: &Function,
    usage: &Usage,
    lp: &Loop,
    header: AggId,
    op: &Operand,
    depth: u32,
) -> bool {
    let p = match op {
        Operand::Const(..) => return true,
        Operand::Copy(p) => p,
    };
    if matches!(p.proj[..], [Proj::Deref(Ty::Agg(id)), Proj::Field(_)] if id == header) {
        return true;
    }
    let u = usage.get(p.local);
    if !p.proj.is_empty() || depth > 12 || u.defs != 1 || u.partial_defs != 0 || u.address_taken {
        return false;
    }
    let made = (func.blocks.iter().zip(&lp.body).filter(|(_, b)| **b))
        .flat_map(|(b, _)| &b.stmts)
        .find_map(|s| match s {
            Stmt::Assign(d, rv) if d.local == p.local => Some(rv),
            _ => None,
        });
    match made {
        Some(rv @ (Rvalue::Use(_) | Rvalue::Unary(..) | Rvalue::Binary(..) | Rvalue::Cast(..))) => {
            let mut all = true;
            rvalue_operands(rv, &mut |o| {
                all = all && of_header(func, usage, lp, header, o, depth + 1);
            });
            all
        }
        _ => false,
    }
}

/// The `bool`s assigned once in the function, by a statement of the loop, and that statement: a
/// read of one in the loop is of the value the statement gave it (a later iteration's statement
/// gives it the same comparison of that iteration's values). No pointer writes one: `counted`
/// is asked only of a quiet loop, and a loop that assigns a local whose address is taken is not
/// quiet (`LoopFacts::of`), so such a `bool` never gets here.
fn kept(func: &Function, usage: &Usage, lp: &Loop) -> HashMap<u32, (usize, usize)> {
    let mut kept = HashMap::new();
    for (bi, block) in func.blocks.iter().enumerate() {
        if !lp.body[bi] {
            continue;
        }
        for (si, s) in block.stmts.iter().enumerate() {
            let Stmt::Assign(d, _) = s else { continue };
            let u = usage.get(d.local);
            let once = u.defs == 1 && u.partial_defs == 0;
            if d.proj.is_empty() && once && func.locals[d.local.0 as usize].ty == Ty::Bool {
                kept.insert(d.local.0, (bi, si));
            }
        }
    }
    kept
}

/// The locals the loop assigns that depend, through its assignments, on a local it computes
/// from itself.
fn changing(func: &Function, lp: &Loop) -> HashSet<u32> {
    // Per local the loop assigns: the locals its assignments there read.
    let mut deps: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut add = |dest: &Place, ops: Vec<&Operand>| {
        let list = deps.entry(dest.local.0).or_default();
        list.extend(ops.iter().filter_map(|op| match op {
            Operand::Copy(p) => Some(p.local.0),
            _ => None,
        }));
        // A partial assignment keeps the rest of the local.
        if !dest.proj.is_empty() {
            list.push(dest.local.0);
        }
    };
    for (bi, block) in func.blocks.iter().enumerate() {
        if !lp.body[bi] {
            continue;
        }
        for s in &block.stmts {
            if let Stmt::Assign(dest, rv) = s {
                let mut ops = vec![];
                rvalue_operands(rv, &mut |op| ops.push(op.clone()));
                add(dest, ops.iter().collect());
            }
        }
        if let Terminator::Call {
            dest: Some(dest), ..
        } = &block.term
        {
            let mut ops = vec![];
            term_operands(&block.term, &mut |op| ops.push(op.clone()));
            add(dest, ops.iter().collect());
        }
    }
    // Drop the locals none of whose reads is a local still in the graph, until none is left
    // to drop: those left reach a cycle (a local computed from itself).
    let keys: Vec<u32> = deps.keys().copied().collect();
    let mut outs: HashMap<u32, usize> = HashMap::new();
    let mut users: HashMap<u32, Vec<u32>> = HashMap::new();
    for &k in &keys {
        let mut n = 0;
        for &d in &deps[&k] {
            if deps.contains_key(&d) {
                n += 1;
                users.entry(d).or_default().push(k);
            }
        }
        outs.insert(k, n);
    }
    let mut alive: HashSet<u32> = keys.iter().copied().collect();
    let mut work: Vec<u32> = keys.iter().copied().filter(|k| outs[k] == 0).collect();
    while let Some(k) = work.pop() {
        if !alive.remove(&k) {
            continue;
        }
        for &u in users.get(&k).map_or(&[][..], |v| &v[..]) {
            if let Some(n) = outs.get_mut(&u) {
                *n -= 1;
                if *n == 0 {
                    work.push(u);
                }
            }
        }
    }
    alive
}
