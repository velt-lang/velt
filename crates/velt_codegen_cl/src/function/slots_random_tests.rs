//! No write to a local ever lands in the slot of another whose value is still wanted: random
//! functions, with the planner's slots held against a plain dataflow of each local by itself.
//! The planner's ranges are spans over an order of the blocks, so a wrong order or a wrong span
//! shows here as two values alive in one slot, whatever ways out, joins and loops there are.

use velt_vir::vir::{
    self, BlockId, Const, Local, Operand, Place, Program, Proj, Rvalue, Stmt, Terminator, Ty,
    STR_AGG,
};

use super::slots::plan;
use crate::tests::{int, str_agg, FuncBuilder};

/// xorshift: the same functions in every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// `blocks` blocks of up to three whole writes or reads of `locals` strings. A block goes on to
/// later blocks, to the end, or now and then back.
fn random(r: &mut Random, locals: usize, blocks: usize) -> vir::Function {
    let mut fb = FuncBuilder::internal("f", &[], Ty::Unit);
    let (word, flag) = (fb.local(Ty::U64), fb.local(Ty::Bool));
    let strings: Vec<Local> = (0..locals).map(|_| fb.local(Ty::Agg(STR_AGG))).collect();
    let ids: Vec<BlockId> = (0..blocks).map(|_| fb.block()).collect();
    for (i, &b) in ids.iter().enumerate() {
        for _ in 0..r.below(4) {
            let s = strings[r.below(locals)];
            if r.below(2) == 0 {
                let words = (0..3).map(|n| int(n, Ty::U64)).collect();
                fb.assign(b, s, Rvalue::Aggregate(STR_AGG, words));
            } else {
                let part = Place {
                    local: s,
                    proj: vec![Proj::Field(0)],
                };
                fb.assign(b, word, Rvalue::Use(Operand::Copy(part)));
            }
        }
        let mut to = |r: &mut Random| match r.below(8) {
            0 => ids[r.below(blocks)],
            1 => ids[blocks - 1],
            _ => ids[(i + 1 + r.below(3)).min(blocks - 1)],
        };
        let term = match (i + 1 == blocks, r.below(3)) {
            (true, _) => Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            (_, 0) => Terminator::Goto(to(r)),
            _ => Terminator::Branch {
                cond: Operand::Copy(Place::local(flag)),
                then: to(r),
                els: to(r),
            },
        };
        fb.term(b, term);
    }
    fb.finish()
}

enum Access {
    Write,
    Read,
}

fn access(s: &Stmt, l: Local) -> Option<Access> {
    match s {
        Stmt::Assign(to, _) if to.local == l => Some(Access::Write),
        Stmt::Assign(_, Rvalue::Use(Operand::Copy(from))) if from.local == l => Some(Access::Read),
        _ => None,
    }
}

fn next(t: &Terminator) -> Vec<usize> {
    match t {
        Terminator::Goto(b) => vec![b.0 as usize],
        Terminator::Branch { then, els, .. } => vec![then.0 as usize, els.0 as usize],
        _ => vec![],
    }
}

/// Per block and statement of `f`, whether `l`'s value is wanted right after it: written on some
/// way there, and read on some way on before it is written again.
fn wanted(f: &vir::Function, l: Local) -> Vec<Vec<bool>> {
    let n = f.blocks.len();
    let (mut written, mut read) = (vec![false; n], vec![false; n]); // On entry to each block.
    let after = |b: usize, read: &[bool]| next(&f.blocks[b].term).iter().any(|&s| read[s]);
    written[0] = false;
    let mut reached = vec![false; n];
    reached[0] = true;
    loop {
        let before = (written.clone(), read.clone(), reached.clone());
        for b in 0..n {
            let stmts = &f.blocks[b].stmts;
            let writes = stmts
                .iter()
                .any(|s| matches!(access(s, l), Some(Access::Write)));
            for s in next(&f.blocks[b].term) {
                reached[s] |= reached[b];
                written[s] |= reached[b] && (written[b] || writes);
            }
            read[b] = match stmts.iter().find_map(|s| access(s, l)) {
                Some(Access::Read) => true,
                Some(Access::Write) => false,
                None => after(b, &read),
            };
        }
        if before == (written.clone(), read.clone(), reached.clone()) {
            break;
        }
    }
    (0..n)
        .map(|b| {
            let stmts = &f.blocks[b].stmts;
            let mut has = written[b];
            (0..stmts.len())
                .map(|i| {
                    has |= matches!(access(&stmts[i], l), Some(Access::Write));
                    let on = match stmts[i + 1..].iter().find_map(|s| access(s, l)) {
                        Some(Access::Read) => true,
                        Some(Access::Write) => false,
                        None => after(b, &read),
                    };
                    reached[b] && has && on
                })
                .collect()
        })
        .collect()
}

#[test]
fn values_wanted_at_the_same_time_never_share_a_slot() {
    let program = Program {
        aggs: vec![str_agg()],
        ..Default::default()
    };
    let mut r = Random(0x9e37_79b9_7f4a_7c15);
    let mut shared = 0;
    for round in 0..3000 {
        let (locals, blocks) = (2 + r.below(7), 2 + r.below(14));
        let f = random(&mut r, locals, blocks);
        let memory: Vec<bool> = (f.locals.iter())
            .map(|l| matches!(l.ty, Ty::Agg(_)))
            .collect();
        let slots = plan(&program, &f, &memory, &|_| false).unwrap().local_slot;
        let strings: Vec<usize> = (0..memory.len()).filter(|&i| memory[i]).collect();
        for &kept in &strings {
            let wanted = wanted(&f, Local(kept as u32));
            for &other in strings
                .iter()
                .filter(|&&o| o != kept && slots[o] == slots[kept])
            {
                shared += 1;
                for (b, block) in f.blocks.iter().enumerate() {
                    for (i, s) in block.stmts.iter().enumerate() {
                        let writes = matches!(access(s, Local(other as u32)), Some(Access::Write));
                        assert!(
                            !(writes && wanted[b][i]),
                            "round {round}: bb{b} writes _{other} over _{kept}, still wanted, in \
                             slot {:?}:\n{:#?}",
                            slots[kept],
                            f.blocks
                        );
                    }
                }
            }
        }
    }
    assert!(shared > 1000, "only {shared} pairs shared a slot");
}
