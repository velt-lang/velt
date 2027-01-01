//! Pointers that a function does not let escape: it reads and writes through them and through the
//! addresses of what they point at, and hands them to functions that do no more, but when it
//! returns nothing holds such a pointer any longer. So what one points at may die with the caller's
//! frame (`env_frames`).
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
//! another value. A comparison gives a boolean. A function handing its parameter to itself, or two to
//! each other, keep it if nothing else lets it go.

use rustc_hash::FxHashMap;
use velt_vir::vir::{
    BinOp, Callee, FuncId, Function, Local, Operand, Place, Program, Proj, Rvalue, Stmt, Terminator,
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

/// The most functions looked through for one parameter.
const FARTHEST: usize = 500;

/// Which parameters stay with their callers, as far as it was asked.
#[derive(Default)]
pub(crate) struct Kept {
    known: FxHashMap<(FuncId, usize), bool>,
    /// Per function looked at, what it does with its parameters.
    uses: FxHashMap<FuncId, Option<Uses>>,
}

impl Kept {
    /// Whether what parameter `index` of `func` points at is known to nobody once `func` has
    /// returned. The functions it is handed on to are looked through as they are met; one met again
    /// is taken to keep it, as it does unless another way lets it go.
    pub(crate) fn stays(&mut self, program: &Program, func: FuncId, index: usize) -> bool {
        let mut seen = vec![(func, index)];
        let mut next = 0;
        while let Some(&param) = seen.get(next) {
            next += 1;
            let stays = match self.known.get(&param) {
                Some(true) => continue,
                Some(false) => false,
                None => next <= FARTHEST && self.hands_on(program, param, &mut seen),
            };
            if !stays {
                self.known.insert(param, false);
                self.known.insert((func, index), false);
                return false;
            }
        }
        self.known.extend(seen.into_iter().map(|p| (p, true)));
        true
    }

    /// Whether `param` stays as far as its own function goes; adds the parameters it is handed on to.
    fn hands_on(
        &mut self,
        program: &Program,
        (func, index): (FuncId, usize),
        seen: &mut Vec<(FuncId, usize)>,
    ) -> bool {
        let uses = self.uses.entry(func).or_insert_with(|| {
            let f = program.func(func);
            // A declaration may do anything with what it is given.
            if !f.has_body() {
                return None;
            }
            let params: Vec<Local> = (0..f.params.len() as u32).map(Local).collect();
            uses(&f.whole(), &params)
        });
        let Some(uses) = uses else { return false };
        let bit = 1u64.checked_shl(index as u32).unwrap_or(0);
        if bit == 0 || uses.escaped & bit != 0 {
            return false;
        }
        for (to, i, _) in uses.handed.iter().filter(|h| h.2 & bit != 0) {
            let to = (*to, *i as usize);
            if !seen.contains(&to) {
                seen.push(to);
            }
        }
        true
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
        let mut kept = Kept::default();
        (program.funcs.iter().enumerate())
            .map(|(i, f)| (f.symbol.clone(), kept.stays(&program, FuncId(i as u32), 0)))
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
