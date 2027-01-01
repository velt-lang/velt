//! Pointers that a function does not let escape: it reads and writes through them and through the
//! addresses of what they point at, and hands them to functions that do no more, but when it
//! returns nothing holds such a pointer any longer. So what one points at may die with the caller's
//! frame (`frame_envs`).
//!
//! A pointer is followed through the locals it is copied to, offset in, cast in or built into
//! (`taint`). It escapes when one of them
//! - is stored through a pointer (into memory that outlives the call, for all this analysis knows),
//! - is returned,
//! - has its own address taken (whoever gets that can read the pointer out of it),
//! - is given to a call through a pointer, to an extern, to a function declared here and defined
//!   elsewhere, or to a parameter that lets it escape.
//!
//! Reads and writes *through* the pointer are its use, and a value read out of what it points at is
//! another value. A comparison gives a boolean. The parameters are decided over the whole program
//! as a greatest fixpoint, so that a function handing its parameter to itself, or two to each
//! other, keep it if nothing else lets it go.

use rustc_hash::FxHashMap;
use velt_vir::vir::{
    BinOp, Callee, FuncId, Function, Local, Operand, Place, Program, Proj, Rvalue, Stmt,
    Terminator, Ty,
};

/// What a body does with the pointers in some of its locals (the seeds), whatever its callees do
/// with those they are given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Uses {
    /// The seeds (by their number among the seeds) that escape in the body itself.
    pub(crate) escaped: u64,
    /// Those handed on: the function called, the argument's index, the seeds in it.
    pub(crate) handed: Vec<(FuncId, u32, u64)>,
}

/// More seeds than a mask has bits are not followed.
const MOST: usize = 64;

/// Does the value of `place` hold what its local holds (no pointer is followed to get it)?
fn direct(place: &Place) -> bool {
    !place.proj.iter().any(|p| matches!(p, Proj::Deref(_)))
}

/// The seeds an operand's value may hold.
fn held(op: &Operand, taint: &[u64]) -> u64 {
    match op {
        Operand::Copy(p) if direct(p) => taint[p.local.0 as usize],
        _ => 0,
    }
}

/// The seeds a value made by `rv` may hold.
fn made(rv: &Rvalue, taint: &[u64]) -> u64 {
    match rv {
        Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => held(a, taint),
        Rvalue::Binary(op, a, b) => match op {
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 0,
            _ => held(a, taint) | held(b, taint),
        },
        // The address of something inside what a seed points at is a pointer into it. The address
        // of a local that holds a seed is looked at by `uses`.
        Rvalue::AddrOf(p) if !direct(p) => taint[p.local.0 as usize],
        Rvalue::AddrOf(_) => 0,
        Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
            ops.iter().fold(0, |all, o| all | held(o, taint))
        }
    }
}

/// What `func` does with the pointers its locals `seeds` hold at first. `None`: more seeds than are
/// followed.
pub(crate) fn uses(func: &Function, seeds: &[Local]) -> Option<Uses> {
    if seeds.len() > MOST {
        return None;
    }
    let mut taint = vec![0u64; func.locals.len()];
    for (i, l) in seeds.iter().enumerate() {
        taint[l.0 as usize] |= 1 << i;
    }
    // Which locals may hold which seeds: until nothing is added.
    loop {
        let mut grew = false;
        for block in &func.blocks {
            for stmt in &block.stmts {
                let Stmt::Assign(dst, rv) = stmt else {
                    continue;
                };
                let new = made(rv, &taint);
                let at = &mut taint[dst.local.0 as usize];
                if direct(dst) && *at | new != *at {
                    *at |= new;
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    let mut out = Uses::default();
    for block in &func.blocks {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Assign(dst, rv) => {
                    // Stored through a pointer.
                    if !direct(dst) {
                        out.escaped |= made(rv, &taint);
                    }
                    // The address of a local that holds one.
                    if let Rvalue::AddrOf(p) = rv {
                        if direct(p) {
                            out.escaped |= taint[p.local.0 as usize];
                        }
                    }
                }
                // Bytes copied to or from what a pointer points at are not the pointer.
                Stmt::MemCopy { .. }
                | Stmt::MemCopyDyn { .. }
                | Stmt::MemSet { .. }
                | Stmt::Nop => {}
            }
        }
        match &block.term {
            Terminator::Return(op) => out.escaped |= held(op, &taint),
            Terminator::Call { callee, args, .. } => {
                for (i, a) in args.iter().enumerate() {
                    let seeds = held(a, &taint);
                    match callee {
                        _ if seeds == 0 => {}
                        Callee::Func(f) => out.handed.push((*f, i as u32, seeds)),
                        Callee::Extern(_) | Callee::Ptr(_) => out.escaped |= seeds,
                    }
                }
            }
            Terminator::Goto(_)
            | Terminator::Branch { .. }
            | Terminator::Switch { .. }
            | Terminator::Unreachable => {}
        }
    }
    out.handed.retain(|(_, _, seeds)| seeds & !out.escaped != 0);
    Some(out)
}

/// `params[f][i]`: whether pointer parameter `i` of function `f` stays with its caller.
pub(crate) struct Kept {
    params: Vec<Vec<bool>>,
}

impl Kept {
    /// Over the whole program.
    pub(crate) fn of(program: &Program) -> Kept {
        let mut kept = Kept {
            params: (program.funcs.iter())
                // A declaration may do anything with what it is given.
                .map(|f| {
                    let body = f.has_body() && f.params.len() <= MOST;
                    f.params.iter().map(|&t| t == Ty::Ptr && body).collect()
                })
                .collect(),
        };
        // From each parameter, the parameters handed on to it.
        let mut handed: FxHashMap<(usize, usize), Vec<(usize, usize)>> = FxHashMap::default();
        let mut work: Vec<(usize, usize)> = vec![];
        for (fi, func) in program.funcs.iter().enumerate() {
            if !kept.params[fi].contains(&true) {
                continue;
            }
            let func = func.whole();
            let seeds: Vec<Local> = (0..func.params.len() as u32).map(Local).collect();
            let Some(uses) = uses(&func, &seeds) else {
                continue;
            };
            let each = |mask: u64| (0..seeds.len()).filter(move |i| mask >> i & 1 == 1);
            for p in each(uses.escaped) {
                if std::mem::replace(&mut kept.params[fi][p], false) {
                    work.push((fi, p));
                }
            }
            for (callee, i, mask) in uses.handed {
                let to = (callee.0 as usize, i as usize);
                handed
                    .entry(to)
                    .or_default()
                    .extend(each(mask).map(|p| (fi, p)));
            }
        }
        // One handed to a parameter that is no pointer of a function with a body.
        let to: Vec<(usize, usize)> = handed.keys().copied().collect();
        work.extend(to.into_iter().filter(|&(f, i)| !kept.get(f, i)));
        while let Some(param) = work.pop() {
            for (fi, pi) in handed.remove(&param).into_iter().flatten() {
                if std::mem::replace(&mut kept.params[fi][pi], false) {
                    work.push((fi, pi));
                }
            }
        }
        kept
    }

    /// Whether parameter `index` of function `func` stays with its caller.
    pub(crate) fn get(&self, func: usize, index: usize) -> bool {
        (self.params.get(func))
            .and_then(|ps| ps.get(index))
            .copied()
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use velt_vir::vir::{BinOp, Callee, Const, Operand, Place, Proj, Rvalue, Stmt, Ty};

    fn unit() -> Operand {
        Operand::Const(Const::Unit, Ty::Unit)
    }

    /// `(*p as i64)`
    fn at(p: Local) -> Place {
        deref(p, Ty::I64)
    }

    /// A program of small functions, and by name whether each one's first parameter stays.
    fn kept() -> Vec<(String, bool)> {
        let mut pb = ProgramBuilder::new();
        let pair = pb.agg("pair", 16, 8, &[(Ty::I64, 0), (Ty::I64, 8)]);
        let sink = pb.ext("sink", &[Ty::Ptr], Ty::Unit, false);

        // Reads and writes through it.
        let mut fb = FuncBuilder::internal("uses", &[Ty::Ptr], Ty::I64);
        let (p, x) = (fb.param(0), fb.local(Ty::I64));
        let b = fb.block();
        fb.assign(b, x, Rvalue::Use(copy_place(at(p))));
        fb.push(b, Stmt::Assign(at(p), Rvalue::Use(int(1, Ty::I64))));
        fb.ret(b, copy_local(x));
        let uses = pb.add(fb.finish());

        // Stores it through its second parameter.
        let mut fb = FuncBuilder::internal("stores", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
        let (p, q) = (fb.param(0), fb.param(1));
        let b = fb.block();
        fb.push(
            b,
            Stmt::Assign(deref(q, Ty::Ptr), Rvalue::Use(copy_local(p))),
        );
        fb.ret(b, unit());
        let stores = pb.add(fb.finish());

        let mut fb = FuncBuilder::internal("returns", &[Ty::Ptr], Ty::Ptr);
        let (p, q) = (fb.param(0), fb.local(Ty::Ptr));
        let b = fb.block();
        fb.assign(b, q, bin(BinOp::PtrAdd, copy_local(p), int(8, Ty::I64)));
        fb.ret(b, copy_local(q));
        pb.add(fb.finish());

        // Hands it on to one that keeps it, and to itself.
        let again = pb.reserve();
        let mut fb = FuncBuilder::internal("hands_on", &[Ty::Ptr], Ty::Unit);
        let (p, x) = (fb.param(0), fb.local(Ty::I64));
        let b = fb.block();
        let b = fb.call(b, Callee::Func(uses), vec![copy_local(p)], Some(x));
        let b = fb.call(b, Callee::Func(again), vec![copy_local(p)], None);
        fb.ret(b, unit());
        pb.set(again, fb.finish());

        // Hands it to one that stores it.
        let mut fb = FuncBuilder::internal("hands_to_store", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
        let (p, q) = (fb.param(0), fb.param(1));
        let b = fb.block();
        let b = fb.call(
            b,
            Callee::Func(stores),
            vec![copy_local(p), copy_local(q)],
            None,
        );
        fb.ret(b, unit());
        pb.add(fb.finish());

        // The address of a field of what it points at goes to an extern.
        let mut fb = FuncBuilder::internal("field_out", &[Ty::Ptr], Ty::Unit);
        let (p, f) = (fb.param(0), fb.local(Ty::Ptr));
        let b = fb.block();
        let field = Place {
            local: p,
            proj: [Proj::Deref(Ty::Agg(pair)), Proj::Field(1)].into(),
        };
        fb.assign(b, f, Rvalue::AddrOf(field));
        let b = fb.call(b, Callee::Extern(sink), vec![copy_local(f)], None);
        fb.ret(b, unit());
        pb.add(fb.finish());

        // A value read out of what it points at goes to an extern: another value.
        let mut fb = FuncBuilder::internal("value_out", &[Ty::Ptr], Ty::Unit);
        let (p, v) = (fb.param(0), fb.local(Ty::Ptr));
        let b = fb.block();
        fb.assign(b, v, Rvalue::Use(copy_place(deref(p, Ty::Ptr))));
        let b = fb.call(b, Callee::Extern(sink), vec![copy_local(v)], None);
        fb.ret(b, unit());
        pb.add(fb.finish());

        // Called through a pointer with it.
        let mut fb = FuncBuilder::internal("through", &[Ty::Ptr, Ty::Ptr], Ty::Unit);
        let (p, code) = (fb.param(0), fb.param(1));
        let b = fb.block();
        let callee = Callee::ptr(copy_local(code), vec![Ty::Ptr], Ty::Unit);
        let b = fb.call(b, callee, vec![copy_local(p)], None);
        fb.ret(b, unit());
        pb.add(fb.finish());

        let program = pb.finish();
        let kept = Kept::of(&program);
        (program.funcs.iter().enumerate())
            .map(|(i, f)| (f.symbol.clone(), kept.get(i, 0)))
            .collect()
    }

    #[test]
    fn a_pointer_stays_unless_it_is_stored_returned_or_handed_to_the_unknown() {
        let expected = [
            ("uses", true),
            ("stores", false),
            ("returns", false),
            ("hands_on", true),
            ("hands_to_store", false),
            ("field_out", false),
            ("value_out", true),
            ("through", false),
        ];
        let kept = kept();
        for (name, stays) in expected {
            let found = kept.iter().find(|(n, _)| n == name).map(|(_, k)| *k);
            assert_eq!(found, Some(stays), "{name}");
        }
    }
}
