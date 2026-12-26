//! The ways out of a function with an error of a callee become one (`thrown_exits`).
//!
//! After each call that threw, a function notes the call's place where the error has none (std's
//! `fillThrownAt(loc)`, #7066) and makes the error its own: the same few statements at each, but for
//! the place and where the error is read from. In a program whose calls through `any` may throw,
//! those are nearly all calls, and a function inlined brings its own along. The ways that end the
//! same jump to one copy of them, with the place and the error in locals.
//!
//! Only at `Speed`: `velt dev` compares functions by calls whose own operand is the place
//! (velt_vir `fingerprint.rs`).

#[cfg(test)]
mod tests;

use velt_vir::vir::{
    AggLayout, BasicBlock, BlockId, Callee, FuncId, Function, Local, LocalDecl, Operand, Place,
    Program, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::locals::place_ty;
use crate::srclocs::push_stmt;

/// std's `fillThrownAt`, where the program has it.
pub(crate) fn hook(program: &Program) -> Option<FuncId> {
    let name = velt_vir::mangle::mangle(velt_common::std_hook!(fill_thrown_at));
    let at = program.funcs.iter().position(|f| f.symbol == name)?;
    Some(FuncId(at as u32))
}

/// What the ways of one kind have in common.
#[derive(PartialEq)]
struct Way {
    /// The statements after the call, each value read from a local of its own way left open.
    stmts: Vec<Open>,
    term: Terminator,
    unwind: Option<BlockId>,
}

/// A block that goes a [`Way`], and what it brings: the place, then the values left open.
type Leaving = (usize, Vec<Operand>);

#[derive(PartialEq)]
enum Open {
    Same(Stmt),
    /// `place = <a value of this type>`.
    From(Place, Ty),
}

/// Merge `func`'s calls of `fill` that go on the same way; returns whether any was.
pub(crate) fn run(aggs: &[AggLayout], fill: FuncId, func: &mut Function) -> bool {
    let mut ways: Vec<(Way, Vec<Leaving>)> = vec![];
    for (bi, b) in func.blocks.iter().enumerate() {
        let Terminator::Call {
            callee: Callee::Func(f),
            args,
            dest: None,
            next,
            unwind,
        } = &b.term
        else {
            continue;
        };
        if *f != fill || args.len() != 1 {
            continue;
        }
        let after = &func.blocks[next.0 as usize];
        let (stmts, mut values) = open(aggs, func, &after.stmts);
        values.insert(0, args[0].clone());
        let way = Way {
            stmts,
            term: after.term.clone(),
            unwind: *unwind,
        };
        match ways.iter_mut().find(|(w, _)| *w == way) {
            Some((_, from)) => from.push((bi, values)),
            None => ways.push((way, vec![(bi, values)])),
        }
    }
    let mut changed = false;
    for (way, from) in ways {
        if from.len() < 2 {
            continue;
        }
        share(func, fill, way, from);
        changed = true;
    }
    changed
}

/// `stmts` with each value read from a local, which nothing before it in them writes, left open;
/// and those values, in order. They are read before the statements then, so past a write through a
/// pointer that may point at one of this function's locals (`p = &r`, an inlined callee's result
/// slot) nothing is left open. A parameter that still holds what the caller gave points at none.
fn open(aggs: &[AggLayout], func: &Function, stmts: &[Stmt]) -> (Vec<Open>, Vec<Operand>) {
    let mut written: Vec<Local> = vec![];
    let mut values = vec![];
    let mut opened = Vec::with_capacity(stmts.len());
    // What a statement of another kind writes isn't followed: from there on they are compared whole.
    let mut known = true;
    let given = |p: &Place| {
        (p.local.0 as usize) < func.params.len()
            && matches!(p.proj.first(), Some(Proj::Deref(_)))
            && !(p.proj[1..].iter()).any(|q| matches!(q, Proj::Deref(_)))
            && !assigned(func, p.local)
    };
    let in_frame = |p: &Place| !p.proj.iter().any(|q| matches!(q, Proj::Deref(_)));
    for s in stmts {
        match s {
            Stmt::Nop => continue,
            Stmt::Assign(to, Rvalue::Use(value @ Operand::Copy(from))) => {
                let ty = place_ty(aggs, func, from).filter(|t| !matches!(t, Ty::Agg(_) | Ty::Unit));
                match ty {
                    Some(ty) if known && in_frame(from) && !written.contains(&from.local) => {
                        opened.push(Open::From(to.clone(), ty));
                        values.push(value.clone());
                    }
                    _ => opened.push(Open::Same(s.clone())),
                }
                written.push(to.local);
                known &= in_frame(to) || given(to);
            }
            Stmt::Assign(to, _) => {
                opened.push(Open::Same(s.clone()));
                written.push(to.local);
                known &= in_frame(to) || given(to);
            }
            _ => {
                opened.push(Open::Same(s.clone()));
                known = false;
            }
        }
    }
    (opened, values)
}

/// Whether `func` writes local `l` itself, or takes its address, through which it may.
fn assigned(func: &Function, l: Local) -> bool {
    let whole = |p: &Place| p.local == l && !matches!(p.proj.first(), Some(Proj::Deref(_)));
    func.blocks.iter().any(|b| {
        let by_call = matches!(&b.term, Terminator::Call { dest: Some(d), .. } if whole(d));
        by_call
            || b.stmts.iter().any(|s| match s {
                Stmt::Assign(to, v) => whole(to) || matches!(v, Rvalue::AddrOf(of) if whole(of)),
                _ => false,
            })
    })
}

/// One copy of `way` for the blocks `from`, each with its place and the values left open.
fn share(func: &mut Function, fill: FuncId, way: Way, from: Vec<Leaving>) {
    let mut local = |ty: Ty| {
        func.locals.push(LocalDecl::new(ty, None));
        Local(func.locals.len() as u32 - 1)
    };
    let place = local(Ty::Ptr);
    let mut holds = vec![place];
    let mut stmts = Vec::with_capacity(way.stmts.len());
    for s in way.stmts {
        stmts.push(match s {
            Open::Same(s) => s,
            Open::From(to, ty) => {
                let l = local(ty);
                holds.push(l);
                Stmt::Assign(to, Rvalue::Use(Operand::Copy(Place::local(l))))
            }
        });
    }
    let call = push_block(
        func,
        BasicBlock {
            stmts: vec![],
            term: Terminator::Unreachable,
        },
    );
    let next = push_block(
        func,
        BasicBlock {
            stmts,
            term: way.term,
        },
    );
    func.blocks[call.0 as usize].term = Terminator::Call {
        callee: Callee::Func(fill),
        args: vec![Operand::Copy(Place::local(place))],
        dest: None,
        next,
        unwind: way.unwind,
    };
    for (bi, values) in from {
        for (l, v) in holds.iter().zip(values) {
            push_stmt(
                func,
                bi,
                Stmt::Assign(Place::local(*l), Rvalue::Use(v)),
                None,
            );
        }
        func.blocks[bi].term = Terminator::Goto(call);
    }
}

fn push_block(func: &mut Function, block: BasicBlock) -> BlockId {
    if !func.locs.is_empty() {
        func.locs.push(vec![None; block.stmts.len() + 1]);
    }
    func.blocks.push(block);
    BlockId(func.blocks.len() as u32 - 1)
}
