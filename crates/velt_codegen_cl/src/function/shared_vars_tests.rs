//! Locals that share a variable (`shared_vars`): random functions walked at random, once with a place
//! for each local and once with a place for each variable, and a large function that is run.

use velt_vir::vir::{
    self, BlockId, Callee, Const, ExternId, Linkage, Local, Operand, Place, Program, Rvalue, Stmt,
    Terminator, Ty,
};

use super::shared_vars::{assign, plan};
use crate::tests::{copy_local, int, FuncBuilder};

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

/// `blocks` blocks that write and read `locals` numbers, near blocks mostly the same ones, and go on to
/// later blocks, now and then back. Some end in a call that writes a local, or unwinds to another block.
fn random(r: &mut Random, locals: usize, blocks: usize) -> vir::Function {
    let mut fb = FuncBuilder::internal("f", &[Ty::I64], Ty::Unit);
    let (param, sink, flag) = (fb.param(0), fb.local(Ty::I64), fb.local(Ty::Bool));
    let numbers: Vec<Local> = (0..locals).map(|_| fb.local(Ty::I64)).collect();
    let ids: Vec<BlockId> = (0..blocks).map(|_| fb.block()).collect();
    for (i, &b) in ids.iter().enumerate() {
        let near = |r: &mut Random| match r.below(12) {
            0 => numbers[r.below(locals)],
            _ => numbers[(i * locals / blocks + r.below(2)) % locals],
        };
        for _ in 0..r.below(4) {
            let l = near(r);
            match r.below(3) {
                0 => fb.assign(b, l, Rvalue::Use(int(1, Ty::I64))),
                1 => {
                    let from = near(r);
                    fb.assign(b, l, Rvalue::Use(copy_local(from)));
                }
                _ => fb.assign(b, sink, Rvalue::Use(copy_local(l))),
            }
        }
        let to = |r: &mut Random| match r.below(9) {
            0 => ids[r.below(blocks)],
            1 => ids[blocks - 1],
            _ => ids[(i + 1 + r.below(3)).min(blocks - 1)],
        };
        let term = match (i + 1 == blocks, r.below(4)) {
            (true, _) => Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            (_, 0) => Terminator::Goto(to(r)),
            (_, 1) => Terminator::Call {
                callee: Callee::Extern(ExternId(0)),
                args: vec![copy_local([param, near(r)][r.below(2)])],
                dest: Some(Place::local(near(r))),
                next: to(r),
                unwind: (r.below(3) > 0).then(|| to(r)),
            },
            _ => Terminator::Branch {
                cond: copy_local(flag),
                then: to(r),
                els: to(r),
            },
        };
        fb.term(b, term);
    }
    fb.finish()
}

/// What each local, and each variable, holds on one way through a function: which write gave it that.
struct Walk<'a> {
    with: &'a [u32],
    own: Vec<Option<u32>>,
    shared: Vec<Option<u32>>,
    writes: u32,
}

impl Walk<'_> {
    fn write(&mut self, l: Local) {
        let i = l.0 as usize;
        self.writes += 1;
        self.own[i] = Some(self.writes);
        self.shared[self.with[i] as usize] = Some(self.writes);
    }

    /// Whether a read of `o` finds what was written; one of a local nothing was written to finds nothing.
    fn finds(&self, o: &Operand) -> bool {
        let Operand::Copy(p) = o else { return true };
        let i = p.local.0 as usize;
        self.own[i].is_none() || self.own[i] == self.shared[self.with[i] as usize]
    }

    /// Up to 60 blocks of `f`; the block where a read finds another local's value.
    fn wrong(mut self, r: &mut Random, f: &vir::Function) -> Option<usize> {
        self.write(Local(0));
        let mut b = 0;
        for _ in 0..60 {
            for s in &f.blocks[b].stmts {
                if let Stmt::Assign(to, Rvalue::Use(from)) = s {
                    if !self.finds(from) {
                        return Some(b);
                    }
                    self.write(to.local);
                }
            }
            let next = match &f.blocks[b].term {
                Terminator::Goto(b) => *b,
                Terminator::Branch { then, els, .. } => [*then, *els][r.below(2)],
                Terminator::Call {
                    args,
                    dest: Some(dest),
                    next,
                    unwind,
                    ..
                } => {
                    if !self.finds(&args[0]) {
                        return Some(b);
                    }
                    match unwind.filter(|_| r.below(2) == 0) {
                        Some(pad) => pad,
                        None => {
                            self.write(dest.local);
                            *next
                        }
                    }
                }
                _ => return None,
            };
            b = next.0 as usize;
        }
        None
    }
}

#[test]
fn a_read_finds_what_its_own_local_was_given() {
    let mut r = Random(0x9e37_79b9_7f4a_7c15);
    let mut sharing = 0;
    for round in 0..8000 {
        let (locals, blocks) = (3 + r.below(12), 4 + r.below(30));
        let f = random(&mut r, locals, blocks);
        let with = assign(&f, &vec![true; f.locals.len()]);
        sharing += (0..).zip(&with).filter(|(i, w)| i != *w).count();
        for _ in 0..30 {
            let walk = Walk {
                with: &with,
                own: vec![None; with.len()],
                shared: vec![None; with.len()],
                writes: 0,
            };
            if let Some(b) = walk.wrong(&mut r, &f) {
                panic!(
                    "round {round}: bb{b} reads another's value, {with:?}:\n{:#?}",
                    f.blocks
                );
            }
        }
    }
    assert!(sharing > 4000, "only {sharing} locals shared a variable");
}

/// `arms` arms in a loop, each with two locals written in two blocks and read in a third.
fn arms(arms: i128) -> Program {
    let mut fb = FuncBuilder::new("velt_main", &[], Ty::I32, Linkage::Export);
    let (turn, sum, more) = (fb.local(Ty::I64), fb.local(Ty::I64), fb.local(Ty::Bool));
    let (entry, head, choose, on, end) =
        (fb.block(), fb.block(), fb.block(), fb.block(), fb.block());
    let add = |a: Local, b: Operand| Rvalue::Binary(vir::BinOp::Add, copy_local(a), b);
    let less = |a: Local, b: i128| Rvalue::Binary(vir::BinOp::Lt, copy_local(a), int(b, Ty::I64));
    fb.assign(entry, turn, Rvalue::Use(int(0, Ty::I64)));
    fb.assign(entry, sum, Rvalue::Use(int(0, Ty::I64)));
    fb.term(entry, Terminator::Goto(head));
    fb.assign(head, more, less(turn, arms));
    let branch = |cond: Local, then: BlockId, els: BlockId| Terminator::Branch {
        cond: copy_local(cond),
        then,
        els,
    };
    fb.term(head, branch(more, choose, end));
    let mut cases = vec![];
    for i in 0..arms {
        let (x, y) = (fb.local(Ty::I64), fb.local(Ty::I64));
        let (first, one, two, join) = (fb.block(), fb.block(), fb.block(), fb.block());
        cases.push((i, first));
        fb.term(first, branch(more, one, two));
        for (b, n) in [(one, i), (two, -1)] {
            fb.assign(b, x, Rvalue::Use(int(n, Ty::I64)));
            fb.assign(b, y, add(turn, int(n, Ty::I64)));
            fb.term(b, Terminator::Goto(join));
        }
        fb.assign(join, sum, add(sum, copy_local(x)));
        fb.assign(join, sum, add(sum, copy_local(y)));
        fb.term(join, Terminator::Goto(on));
    }
    let choice = Terminator::Switch {
        value: copy_local(turn),
        cases,
        default: end,
    };
    fb.term(choose, choice);
    fb.assign(on, turn, add(turn, int(1, Ty::I64)));
    fb.term(on, Terminator::Goto(head));
    // Each arm added its number three times.
    let right = fb.local(Ty::Bool);
    let want = int(3 * arms * (arms - 1) / 2, Ty::I64);
    fb.assign(
        end,
        right,
        Rvalue::Binary(vir::BinOp::Eq, copy_local(sum), want),
    );
    let (good, bad) = (fb.block(), fb.block());
    fb.term(end, branch(right, good, bad));
    fb.term(good, Terminator::Return(int(7, Ty::I32)));
    fb.term(bad, Terminator::Return(int(1, Ty::I32)));
    Program {
        funcs: vec![fb.finish()],
        ..Default::default()
    }
}

#[test]
fn a_function_with_an_arm_for_each_type_has_the_variables_of_one_arm() {
    let program = arms(400);
    let f = &program.funcs[0];
    let mut variables = plan(f, |_| true).expect("a large one");
    variables.sort_unstable();
    variables.dedup();
    assert!(variables.len() < 10, "{variables:?}");
    assert_eq!(crate::tests::jit::run(&program, false).unwrap().0, 7);
    // A small one is left as it is.
    let small = arms(20);
    let f = &small.funcs[0];
    assert!(plan(f, |_| true).is_none());
}

/// The same of locals in memory and their stack slots (`slots`): a call that unwinds leaves what was there.
#[test]
fn a_read_finds_what_its_own_local_was_given_in_memory() {
    let mut r = Random(0x2545_f491_4f6c_dd1d);
    let mut sharing = 0;
    for round in 0..8000 {
        let (locals, blocks) = (3 + r.below(12), 4 + r.below(30));
        let f = random(&mut r, locals, blocks);
        // All but the parameter and the flag, which keep a place of their own.
        let memory: Vec<bool> = (0..f.locals.len()).map(|i| i == 1 || i > 2).collect();
        let slots = super::slots::plan(&Program::default(), &f, &memory, &|_| false);
        let slots = slots.expect("a plan").local_slot;
        let first = |i: usize| slots.iter().position(|s| *s == slots[i]).unwrap_or(i) as u32;
        let own = |i: usize| if memory[i] { first(i) } else { i as u32 };
        let with: Vec<u32> = (0..slots.len()).map(own).collect();
        sharing += (0..).zip(&with).filter(|(i, w)| i != *w).count();
        for _ in 0..30 {
            let walk = Walk {
                with: &with,
                own: vec![None; with.len()],
                shared: vec![None; with.len()],
                writes: 0,
            };
            if let Some(b) = walk.wrong(&mut r, &f) {
                panic!(
                    "round {round}: bb{b} reads another's value, {with:?}:\n{:#?}",
                    f.blocks
                );
            }
        }
    }
    assert!(sharing > 4000, "only {sharing} locals shared a slot");
}
