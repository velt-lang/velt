//! Lifetimes ([`Scan::lifetimes`]) of hand-made and of many small random functions, against what they
//! promise: a local lives at each of its accesses, whichever way control came, and what is written
//! into it lives on to where it is read.

use super::*;
use crate::vir::{
    AggId, BasicBlock, BlockId, Const, ExternId, Function, Inline, Linkage, Local, LocalDecl,
    Program,
};

/// The locals 0 to `N - 1` are aggregates, `N` to `2N - 1` pointers, each to one of them.
const N: u32 = 3;

/// What a statement does with the aggregate `x`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    /// `p = &x`
    Address(u32),
    /// `x = { 1 }`
    Write(u32),
    /// `x.0 = 1`
    Part(u32),
    /// `n = x.0`
    Read(u32),
    /// `n = *p`, `p` its pointer
    Through(u32),
}

fn agg() -> AggId {
    AggId(0)
}

fn one() -> Operand {
    Operand::Const(Const::int(1), Ty::U64)
}

fn at(local: u32, proj: Vec<Proj>) -> Place {
    Place {
        local: Local(local),
        proj: proj.into(),
    }
}

fn stmt(d: Do) -> Stmt {
    let n = at(2 * N, vec![]);
    match d {
        Do::Address(x) => Stmt::Assign(at(N + x, vec![]), Rvalue::AddrOf(at(x, vec![]))),
        Do::Write(x) => Stmt::Assign(at(x, vec![]), Rvalue::Aggregate(agg(), vec![one()])),
        Do::Part(x) => Stmt::Assign(at(x, vec![Proj::Field(0)]), Rvalue::Use(one())),
        Do::Read(x) => Stmt::Assign(n, Rvalue::Use(Operand::Copy(at(x, vec![Proj::Field(0)])))),
        Do::Through(x) => Stmt::Assign(
            n,
            Rvalue::Use(Operand::Copy(at(N + x, vec![Proj::Deref(Ty::U64)]))),
        ),
    }
}

/// A function of `blocks`: what each does, and where it goes.
fn func(blocks: &[(Vec<Do>, Vec<u32>)]) -> Function {
    let ty = |i: u32| match i / N {
        0 => Ty::Agg(agg()),
        1 => Ty::Ptr,
        _ => Ty::U64,
    };
    let to = |ways: &[u32]| match *ways {
        [] => Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        [b] => Terminator::Goto(BlockId(b)),
        [a, b, ..] => Terminator::Branch {
            cond: Operand::Const(Const::Bool(true), Ty::Bool),
            then: BlockId(a),
            els: BlockId(b),
        },
    };
    Function {
        locals: (0..=2 * N).map(|i| LocalDecl::new(ty(i), None)).collect(),
        blocks: (blocks.iter())
            .map(|(does, ways)| BasicBlock {
                stmts: does.iter().map(|d| stmt(*d)).collect(),
                term: to(ways),
            })
            .collect(),
        symbol: "f".into(),
        params: vec![],
        ret: Ty::Unit,
        linkage: Linkage::Internal,
        locs: vec![],
        param_attrs: vec![],
        is_poll: false,
        cold: false,
        rare: false,
        keeps_registers: false,
        target: crate::simd::ExtSet::NONE,
        baseline: false,
        inline: Inline::Default,
        inline_calls: vec![],
        stops_unwind: false,
        called_by_name: false,
        c_abi: None,
        object_facts: None,
        packed: Default::default(),
    }
}

fn lifetimes(f: &Function) -> Vec<Lifetimes> {
    let shared: Vec<bool> = (0..f.locals.len()).map(|i| i < N as usize).collect();
    let scan = Scan::new(
        &Program::default(),
        f,
        &memory_locals(f).expect("its places are of its locals"),
        &shared,
    );
    assert!(!scan.escaped.contains(&true));
    scan.lifetimes(&shared)
}

/// Runs `blocks` along random ways: every access is to a local that lives, and a read gives what was
/// written last, though each begin and end wipes it.
fn holds(blocks: &[(Vec<Do>, Vec<u32>)], random: &mut impl FnMut(u32) -> u32) {
    let lives = lifetimes(&func(blocks));
    // (One without lifetimes lives all along.)
    let bound = |x: u32| lives.iter().any(|l| l.begin.iter().any(|p| p.1 == x));
    let place = |x: u32| (!bound(x)).then_some((0, 0));
    let addressed = |x: u32| blocks.iter().any(|b| b.0.contains(&Do::Address(x)));
    for _ in 0..20 {
        // Per local: the numbers of its last whole write and of the last one of a part, and what its
        // memory holds of them while it lives.
        let mut written = [(0u32, 0u32); N as usize];
        let mut memory = [0, 1, 2].map(place);
        let (mut b, mut writes) = (0u32, 0u32);
        for _ in 0..30 {
            let (does, ways) = &blocks[b as usize];
            let l = &lives[b as usize];
            l.over.iter().for_each(|x| memory[*x as usize] = None);
            for i in 0..=does.len() as u32 {
                for (_, x) in l.begin.iter().filter(|p| p.0 == i) {
                    memory[*x as usize] = Some((0, 0));
                }
                let Some(&d) = does.get(i as usize) else {
                    break;
                };
                let (x, reads) = match d {
                    Do::Through(x) if !addressed(x) => continue,
                    Do::Read(x) | Do::Through(x) => (x as usize, true),
                    Do::Address(x) => (x as usize, false),
                    Do::Write(x) | Do::Part(x) => {
                        writes += 1;
                        for held in [Some(&mut written[x as usize]), memory[x as usize].as_mut()] {
                            match (held, d) {
                                (Some(held), Do::Write(_)) => *held = (writes, 0),
                                (Some(held), _) => held.1 = writes,
                                (None, _) => {}
                            }
                        }
                        (x as usize, false)
                    }
                };
                let place = memory[x];
                assert!(place.is_some(), "{d:?} in {b} of {blocks:?}: {lives:?}");
                if reads {
                    assert_eq!(
                        place,
                        Some(written[x]),
                        "{d:?} in {b} of {blocks:?}: {lives:?}"
                    );
                }
                for (_, x) in l.end.iter().filter(|p| p.0 == i) {
                    memory[*x as usize] = None;
                }
            }
            match ways.len() as u32 {
                0 => break,
                n => b = ways[random(n) as usize],
            }
        }
    }
}

#[test]
fn a_local_lives_at_each_access_and_to_each_read_on_every_way() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as u32 % n
    };
    for _ in 0..4000 {
        let n = 1 + random(6);
        let blocks: Vec<_> = (0..n)
            .map(|_| {
                let does = (0..random(5))
                    .map(|_| {
                        let x = random(N);
                        match random(5) {
                            0 => Do::Address(x),
                            1 => Do::Write(x),
                            2 => Do::Part(x),
                            3 => Do::Read(x),
                            _ => Do::Through(x),
                        }
                    })
                    .collect();
                (does, (0..random(3)).map(|_| random(n)).collect())
            })
            .collect();
        holds(&blocks, &mut random);
    }
}

/// Temporaries one after another live one at a time, those of two branches too, and one that a loop
/// makes anew each time does not live around it.
#[test]
fn locals_live_no_longer_than_they_are_needed() {
    let used = |x| vec![Do::Address(x), Do::Write(x), Do::Through(x)];
    let l = lifetimes(&func(&[([used(0), used(1)].concat(), vec![])]));
    assert_eq!(l[0].begin, [(0, 0), (3, 1)]);
    assert_eq!(l[0].end, [(2, 0), (5, 1)]);
    let branches = [
        (vec![], vec![1, 2]),
        (used(0), vec![3]),
        (used(1), vec![3]),
        (vec![], vec![1, 4]),
        (vec![], vec![]),
    ];
    let l = lifetimes(&func(&branches));
    assert_eq!(
        (&l[1].begin[..], &l[1].end[..]),
        (&[(0, 0)][..], &[(2, 0)][..])
    );
    assert_eq!(
        (&l[2].begin[..], &l[2].end[..]),
        (&[(0, 1)][..], &[(2, 1)][..])
    );
    // Written before a branch and read in one way out of it: over on the other.
    let l = lifetimes(&func(&[
        (vec![Do::Address(0), Do::Write(0)], vec![1, 2]),
        (vec![Do::Through(0)], vec![]),
        (vec![], vec![]),
    ]));
    assert_eq!((&l[1].end[..], &l[2].over[..]), (&[(0, 0)][..], &[0][..]));
    assert!(l[1].over.is_empty() && l[0].end.is_empty());
}

/// The landing pad of a call that unwinds finds what its local had before: the last result it gave.
#[test]
fn a_result_is_kept_for_the_landing_pad_of_the_call_that_gives_the_next() {
    let mut f = func(&[
        (vec![], vec![1]),
        (vec![], vec![2, 3]),
        (vec![Do::Write(1), Do::Read(1)], vec![1]),
        (vec![Do::Read(0)], vec![]),
    ]);
    let call = |unwind| Terminator::Call {
        callee: Callee::Extern(ExternId(0)),
        args: vec![],
        dest: Some(at(0, vec![])),
        next: BlockId(2),
        unwind,
    };
    f.blocks[1].term = call(Some(BlockId(3)));
    let ends = |f: &Function| lifetimes(f)[2].over.clone();
    assert_eq!(ends(&f), [0; 0]);
    // One that can't unwind keeps nothing for it.
    f.blocks[1].term = call(None);
    assert_eq!(ends(&f), [0]);
}
