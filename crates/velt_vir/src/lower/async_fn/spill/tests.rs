//! The spill analysis on hand-built poll functions: the per-local liveness agrees with the
//! classic dense fixpoint, maybe-written over a subset of the locals is the full analysis
//! restricted to it, and a long function with one suspension costs work linear in its size,
//! also with many locals held across it.

use super::super::{DONE, PLACEHOLDER};
use super::flow::{live_in_at, maybe_written, Accesses, Bits, Susp, Universe, WORDS};
use super::overlap::{interference, LIVE_VISITS, ROW_UNIONS};
use super::reference::interference_reference;
use crate::lower::successors;
use crate::vir::{
    BasicBlock, BlockId, Callee, Const, FuncId, Function, Linkage, Local, LocalDecl, Operand,
    Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

mod many_awaits;

fn func(locals: usize, blocks: Vec<BasicBlock>) -> Function {
    let decl = |ty| LocalDecl {
        ty,
        name: None,
        debug: None,
        lent: false,
        counts_live: false,
    };
    Function {
        symbol: "t$poll".into(),
        params: vec![Ty::Ptr, Ty::Ptr],
        ret: Ty::U32,
        locals: (0..locals)
            .map(|i| decl(if i < 2 { Ty::Ptr } else { Ty::I64 }))
            .collect(),
        blocks,
        linkage: Linkage::Internal,
        locs: vec![],
        param_attrs: vec![],
        is_poll: false,
        cold: false,
        rare: false,
        keeps_registers: false,
        target: crate::simd::ExtSet::NONE,
        baseline: false,
        inline: crate::vir::Inline::Default,
        inline_calls: vec![],
        stops_unwind: false,
        called_by_name: false,
        c_abi: None,
        packed: Default::default(),
    }
}

fn local(l: usize) -> Place {
    Place {
        local: Local(l as u32),
        proj: [].into(),
    }
}

fn int(v: i128, ty: Ty) -> Operand {
    Operand::Const(Const::int(v), ty)
}

fn copy(l: usize) -> Operand {
    Operand::Copy(local(l))
}

fn tag() -> Place {
    Place {
        local: Local(0),
        proj: [Proj::Deref(Ty::Agg(PLACEHOLDER)), Proj::Field(0)].into(),
    }
}

fn block(stmts: Vec<Stmt>, term: Terminator) -> BasicBlock {
    BasicBlock { stmts, term }
}

/// Live-in sets by the textbook fixpoint over gen/kill sets of all locals.
fn dense_liveness(f: &Function) -> Vec<Vec<usize>> {
    use super::flow::{has_deref, stmt_acc, term_acc, Acc};
    let (n, nb) = (f.locals.len(), f.blocks.len());
    let mut gen = vec![Bits::new(n); nb];
    let mut kill = vec![Bits::new(n); nb];
    for b in 0..nb {
        let mut accs = vec![];
        f.blocks[b]
            .stmts
            .iter()
            .for_each(|s| stmt_acc(s, &mut accs));
        term_acc(&f.blocks[b].term, &mut accs);
        for acc in accs {
            let (p, uses, kills) = match acc {
                Acc::Read(p) | Acc::Addr(p) => (p, true, false),
                Acc::Write(p) if has_deref(p) => (p, true, false),
                Acc::Write(p) => (p, false, p.proj.is_empty()),
            };
            let l = p.local.0 as usize;
            if kills {
                kill[b].set(l);
            } else if uses && !kill[b].get(l) {
                gen[b].set(l);
            }
        }
    }
    let mut live = gen.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..nb).rev() {
            let mut out = Bits::new(n);
            for s in successors(&f.blocks[b].term) {
                out.union(&live[s.0 as usize]);
            }
            out.minus(&kill[b]);
            out.union(&gen[b]);
            if out != live[b] {
                live[b] = out;
                changed = true;
            }
        }
    }
    live.iter().map(|s| s.iter().collect()).collect()
}

/// A deterministic pseudo-random function: whole, partial and through-pointer writes, reads,
/// address-taking, branches (loops included), returns and unreachable blocks.
fn random_fn(seed: u64, nb: usize, n: usize) -> Function {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut rnd = move |m: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % m as u64) as usize
    };
    let blocks = (0..nb)
        .map(|_| {
            let stmts = (0..rnd(5))
                .map(|_| {
                    let (d, s) = (rnd(n), rnd(n));
                    let dst = match rnd(4) {
                        0 => Place {
                            local: Local(d as u32),
                            proj: [Proj::Field(0)].into(),
                        },
                        1 => Place {
                            local: Local(d as u32),
                            proj: [Proj::Deref(Ty::I64)].into(),
                        },
                        _ => local(d),
                    };
                    let rv = match rnd(3) {
                        0 => Rvalue::AddrOf(local(s)),
                        1 => Rvalue::Use(int(1, Ty::I64)),
                        _ => Rvalue::Use(copy(s)),
                    };
                    Stmt::Assign(dst, rv)
                })
                .collect();
            let term = match rnd(6) {
                0 => Terminator::Return(copy(rnd(n))),
                1 => Terminator::Unreachable,
                2 | 3 => Terminator::Branch {
                    cond: copy(rnd(n)),
                    then: BlockId(rnd(nb) as u32),
                    els: BlockId(rnd(nb) as u32),
                },
                _ => Terminator::Goto(BlockId(rnd(nb) as u32)),
            };
            block(stmts, term)
        })
        .collect();
    func(n, blocks)
}

#[test]
fn per_local_liveness_matches_the_dense_fixpoint() {
    for seed in 0..300 {
        let f = random_fn(seed, 1 + seed as usize % 23, 2 + seed as usize % 70);
        let all: Vec<usize> = (0..f.blocks.len()).collect();
        assert_eq!(
            live_in_at(&f, &Accesses::of(&f), &all, &Bits::new(f.locals.len())),
            dense_liveness(&f),
            "seed {seed}"
        );
    }
}

#[test]
fn liveness_is_reported_only_for_the_queried_blocks() {
    let f = random_fn(7, 20, 30);
    let full = dense_liveness(&f);
    let got = live_in_at(&f, &Accesses::of(&f), &[3, 11], &Bits::new(f.locals.len()));
    for (b, live) in got.iter().enumerate() {
        let want = if b == 3 || b == 11 { &full[b][..] } else { &[] };
        assert_eq!(live, want, "block {b}");
    }
}

/// Maybe-written by the plain fixpoint over the semantic edges, over all locals.
fn edge_fixpoint_written(f: &Function, s: &Susp) -> Vec<Vec<usize>> {
    let n = f.locals.len();
    let mut out: Vec<Vec<bool>> = vec![vec![false; n]; f.blocks.len()];
    for (b, blk) in f.blocks.iter().enumerate() {
        let mut accs = vec![];
        blk.stmts
            .iter()
            .for_each(|st| super::flow::stmt_acc(st, &mut accs));
        super::flow::term_acc(&blk.term, &mut accs);
        for a in accs {
            if let super::flow::Acc::Write(p) | super::flow::Acc::Addr(p) = a {
                if !super::flow::has_deref(p) {
                    out[b][p.local.0 as usize] = true;
                }
            }
        }
    }
    for &b in &s.starts {
        s.inputs.iter().for_each(|&l| out[b][l] = true);
    }
    let edges = super::flow::semantic_edges(f, &s.extra);
    let mut changed = true;
    while changed {
        changed = false;
        for &(from, to) in &edges {
            let src = out[from].clone();
            for (dst, &w) in out[to].iter_mut().zip(&src) {
                if w && !*dst {
                    *dst = true;
                    changed = true;
                }
            }
        }
    }
    let set = |v: &Vec<bool>| (0..n).filter(|&l| v[l]).collect();
    out.iter().map(set).collect()
}

#[test]
fn maybe_written_matches_the_edge_fixpoint() {
    for seed in 0..300 {
        let f = random_fn(seed + 2000, 1 + seed as usize % 29, 2 + seed as usize % 70);
        let (nb, n) = (f.blocks.len(), f.locals.len());
        let s = Susp {
            extra: vec![(seed as usize % nb, (seed as usize * 5) % nb)],
            starts: vec![1 % nb],
            inputs: vec![seed as usize % n],
        };
        let mut all = Bits::new(n);
        (0..n).for_each(|l| all.set(l));
        let got = maybe_written(&f, &Accesses::of(&f), &s, &Universe::of_set(n, &all));
        let got: Vec<Vec<usize>> = got.iter().map(|b| b.iter().collect()).collect();
        assert_eq!(got, edge_fixpoint_written(&f, &s), "seed {seed}");
    }
}

#[test]
fn maybe_written_over_a_subset_is_the_full_analysis_restricted() {
    for seed in 0..200 {
        let f = random_fn(seed + 1000, 2 + seed as usize % 19, 2 + seed as usize % 90);
        let (nb, n) = (f.blocks.len(), f.locals.len());
        let s = Susp {
            extra: vec![(seed as usize % nb, (seed as usize * 7) % nb)],
            starts: vec![1 % nb],
            inputs: vec![seed as usize % n, 1],
        };
        let mut all = Bits::new(n);
        let mut sub = Bits::new(n);
        for l in 0..n {
            all.set(l);
            if l % 3 != 1 {
                sub.set(l);
            }
        }
        let (ua, us) = (Universe::of_set(n, &all), Universe::of_set(n, &sub));
        let (wa, ws) = (
            maybe_written(&f, &Accesses::of(&f), &s, &ua),
            maybe_written(&f, &Accesses::of(&f), &s, &us),
        );
        for b in 0..nb {
            for l in sub.iter() {
                let i = us.index(l).unwrap();
                assert_eq!(
                    ws[b].get(i),
                    wa[b].get(l),
                    "seed {seed} block {b} local {l}"
                );
            }
        }
    }
}

/// `async function main() { x = …; p = &y; f(t1) … f(tN); await …; use(x, *p) }` as a poll
/// function: block 0 dispatches on the tag, N call blocks with a fresh temporary each, the
/// suspending block, and the resume block.
fn long_poll(n: usize) -> Function {
    // Locals: 0 state, 1 cx, 2 x, 3 p, 4 y, 5 z, then t_i = 6 + 2i and its result 7 + 2i.
    let locals = 6 + 2 * n;
    let (x, p, y, z) = (2, 3, 4, 5);
    let resume = n + 3;
    let mut blocks = vec![block(
        vec![],
        Terminator::Switch {
            value: Operand::Copy(tag()),
            cases: vec![(0, BlockId(1)), (1, BlockId(resume as u32))],
            default: BlockId(resume as u32 + 1),
        },
    )];
    blocks.push(block(
        vec![
            Stmt::Assign(local(x), Rvalue::Use(int(5, Ty::I64))),
            Stmt::Assign(local(p), Rvalue::AddrOf(local(y))),
        ],
        Terminator::Goto(BlockId(2)),
    ));
    for i in 0..n {
        let t = 6 + 2 * i;
        blocks.push(block(
            vec![Stmt::Assign(local(t), Rvalue::Use(int(i as i128, Ty::I64)))],
            Terminator::Call {
                callee: Callee::Func(FuncId(0)),
                args: vec![copy(t), copy(1)],
                dest: Some(local(t + 1)),
                next: BlockId(3 + i as u32),
                unwind: None,
            },
        ));
    }
    blocks.push(block(
        vec![Stmt::Assign(tag(), Rvalue::Use(int(1, Ty::U32)))],
        Terminator::Return(int(0, Ty::U32)),
    ));
    assert_eq!(blocks.len(), resume);
    let deref_p = Place {
        local: Local(p as u32),
        proj: [Proj::Deref(Ty::I64)].into(),
    };
    blocks.push(block(
        vec![
            Stmt::Assign(local(z), Rvalue::Use(Operand::Copy(deref_p))),
            Stmt::Assign(tag(), Rvalue::Use(int(DONE, Ty::U32))),
        ],
        Terminator::Return(copy(x)),
    ));
    blocks.push(block(vec![], Terminator::Unreachable));
    func(locals, blocks)
}

/// Words of dense sets the analysis makes for `f`, and the locals it spills.
fn analysis_work(f: &Function) -> (usize, Vec<usize>) {
    WORDS.with(|w| w.set(0));
    let (spilled, _) = super::analyse(f, &[], &[]);
    (WORDS.with(|w| w.get()), spilled.iter().collect())
}

#[test]
fn a_long_function_with_one_await_costs_linear_work() {
    let (small, s1) = analysis_work(&long_poll(1000));
    let (large, s4) = analysis_work(&long_poll(4000));
    // x (read after the await), p (the pointer read after it) and y (p's pointee).
    assert_eq!(s1, [2, 3, 4]);
    assert_eq!(s4, [2, 3, 4]);
    // Four times the code: linear work grows about 4×, blocks × locals 16×.
    assert!(
        large <= 5 * small,
        "work grew {large} / {small} for 4× the code"
    );
    assert!(large < 64 * 4000, "{large} words for 4000 calls");
}

/// `x_0 = 0; … x_{k-1} = k-1; n other statements; await …; f(x_0, …, x_{k-1})`: k locals held
/// across one suspension, all occupying their storage over the n statements before it.
fn wide_poll(k: usize, n: usize) -> Function {
    // Locals: 0 state, 1 cx, 2 a scratch local, then x_i = 3 + i.
    let x = |i: usize| 3 + i;
    let mut first: Vec<Stmt> = (0..k)
        .map(|i| Stmt::Assign(local(x(i)), Rvalue::Use(int(i as i128, Ty::I64))))
        .collect();
    first.extend((0..n).map(|i| Stmt::Assign(local(2), Rvalue::Use(int(i as i128, Ty::I64)))));
    let blocks = vec![
        block(
            vec![],
            Terminator::Switch {
                value: Operand::Copy(tag()),
                cases: vec![(0, BlockId(1)), (1, BlockId(3))],
                default: BlockId(5),
            },
        ),
        block(first, Terminator::Goto(BlockId(2))),
        block(
            vec![Stmt::Assign(tag(), Rvalue::Use(int(1, Ty::U32)))],
            Terminator::Return(int(0, Ty::U32)),
        ),
        block(
            vec![],
            Terminator::Call {
                callee: Callee::Func(FuncId(0)),
                args: (0..k).map(|i| copy(x(i))).collect(),
                dest: None,
                next: BlockId(4),
                unwind: None,
            },
        ),
        block(
            vec![Stmt::Assign(tag(), Rvalue::Use(int(DONE, Ty::U32)))],
            Terminator::Return(int(0, Ty::U32)),
        ),
        block(vec![], Terminator::Unreachable),
    ];
    func(3 + k, blocks)
}

#[test]
fn interference_of_many_held_locals_grows_each_row_once() {
    let (k, n) = (64, 2000);
    ROW_UNIONS.with(|r| r.set(0));
    let (spilled, interf) = super::analyse(&wide_poll(k, n), &[], &[]);
    let rows = ROW_UNIONS.with(|r| r.get());
    assert_eq!(
        spilled.iter().collect::<Vec<_>>(),
        (3..3 + k).collect::<Vec<_>>()
    );
    for a in 3..3 + k {
        for b in 3..3 + k {
            assert!(
                interf.conflict(a, b),
                "x{} and x{} are held together",
                a - 3,
                b - 3
            );
        }
    }
    // Each local becomes occupied once in the first block and is held again at the start of
    // each later block: rows grow about k × blocks times, not k × statements.
    assert!(
        rows <= 8 * k,
        "{rows} row unions for {k} locals over {n} statements"
    );
}

/// `x = 5; then n blocks laid out against the control flow (each jumps to the block before it);
/// await …; return x`: the dataflow must not take a sweep of the whole function per block.
fn reversed_chain(n: usize) -> Function {
    let (susp, resume) = (n + 2, n + 3);
    let mut blocks = vec![
        block(
            vec![],
            Terminator::Switch {
                value: Operand::Copy(tag()),
                cases: vec![(0, BlockId(1)), (1, BlockId(resume as u32))],
                default: BlockId(resume as u32 + 1),
            },
        ),
        block(
            vec![Stmt::Assign(local(2), Rvalue::Use(int(5, Ty::I64)))],
            Terminator::Goto(BlockId(n as u32 + 1)),
        ),
    ];
    for k in 2..=n + 1 {
        let next = if k == 2 { susp } else { k - 1 };
        blocks.push(block(vec![], Terminator::Goto(BlockId(next as u32))));
    }
    blocks.push(block(
        vec![Stmt::Assign(tag(), Rvalue::Use(int(1, Ty::U32)))],
        Terminator::Return(int(0, Ty::U32)),
    ));
    blocks.push(block(
        vec![Stmt::Assign(tag(), Rvalue::Use(int(DONE, Ty::U32)))],
        Terminator::Return(copy(2)),
    ));
    blocks.push(block(vec![], Terminator::Unreachable));
    func(3, blocks)
}

#[test]
fn blocks_laid_out_against_the_flow_cost_linear_work() {
    let (small, s1) = analysis_work(&reversed_chain(1000));
    let (large, s4) = analysis_work(&reversed_chain(4000));
    assert_eq!(s1, [2]);
    assert_eq!(s4, [2]);
    // Four times the code: linear work grows about 4×, a sweep per block 16×.
    assert!(
        large <= 5 * small,
        "work grew {large} / {small} for 4× the code"
    );
}

#[test]
fn interference_matches_all_pairs_over_the_swept_liveness() {
    for seed in 0..300 {
        let f = random_fn(seed + 3000, 1 + seed as usize % 29, 2 + seed as usize % 60);
        let (nb, n) = (f.blocks.len(), f.locals.len());
        let s = Susp {
            extra: vec![(seed as usize % nb, (seed as usize * 3) % nb)],
            starts: vec![1 % nb],
            inputs: vec![seed as usize % n, (seed as usize * 5 + 1) % n],
        };
        // Every local spilled, or two thirds of them.
        let mut spilled = Bits::new(n);
        (0..n)
            .filter(|l| seed % 2 == 0 || l % 3 != 1)
            .for_each(|l| spilled.set(l));
        // Some locals taken as awaited states, whose tag write kills them (flow.rs `ends_value`).
        let mut starts = Bits::new(n);
        (0..n)
            .filter(|l| seed % 3 == 0 && l % 4 == 2)
            .for_each(|l| starts.set(l));
        let pts = super::pts::points_to(&f, &Accesses::of(&f));
        let got = interference(&f, &Accesses::of(&f), &pts, &spilled, &s, &starts);
        let want = interference_reference(&f, &Accesses::of(&f), &pts, &spilled, &s, &starts);
        for a in 0..n {
            for b in 0..n {
                assert_eq!(
                    got.conflict(a, b),
                    want.conflict(a, b),
                    "seed {seed} locals {a} {b}"
                );
            }
        }
        // The constructor writes both arguments, whether the body reads them or not (#5761).
        let (a, b) = (s.inputs[0], s.inputs[1]);
        assert!(
            got.conflict(a, b) || a == b || !spilled.get(a) || !spilled.get(b),
            "seed {seed}: the inputs {a} and {b} share a slot"
        );
    }
}

#[test]
fn the_lowest_free_offset_is_the_one_searching_again_after_each_bump_finds() {
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    let mut rnd = move |m: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % m
    };
    for _ in 0..3000 {
        let busy: Vec<(u64, u64)> = (0..rnd(12)).map(|_| (rnd(64), rnd(24))).collect();
        let (base, align, size) = (rnd(16), 1 << rnd(4), rnd(20));
        // The search the layout did before: any overlapping one, bump past it, again.
        let mut off = base.next_multiple_of(align);
        while let Some(&(o, os)) = busy.iter().find(|&&(o, os)| off < o + os && o < off + size) {
            off = (o + os).next_multiple_of(align);
        }
        let got = super::lowest_free(base, align, size, busy.clone());
        assert_eq!(
            got, off,
            "base {base} align {align} size {size} busy {busy:?}"
        );
    }
}

/// A local the dispatch block assigns at every poll (a cached lookup, as sync.rs `rw_reader`'s)
/// and that later code reads and writes again before a second suspension: on the semantic CFG it
/// is not written yet at the first suspension, so a field of its own could share bytes with a
/// local held there (an awaited child's state), which the dispatch block's write at the resume
/// would overwrite. It needs no field: every poll sets it before any use.
#[test]
fn a_local_the_dispatch_block_sets_gets_no_field() {
    // Locals: 0 state, 1 cx, 2 set at every poll, 3 held across the first suspension, 4 scratch.
    let blocks = vec![
        block(
            vec![Stmt::Assign(local(2), Rvalue::Use(int(0, Ty::I64)))],
            Terminator::Switch {
                value: Operand::Copy(tag()),
                cases: vec![(0, BlockId(1)), (1, BlockId(3)), (2, BlockId(5))],
                default: BlockId(7),
            },
        ),
        block(
            vec![Stmt::Assign(local(3), Rvalue::Use(int(7, Ty::I64)))],
            Terminator::Goto(BlockId(2)),
        ),
        block(
            vec![Stmt::Assign(tag(), Rvalue::Use(int(1, Ty::U32)))],
            Terminator::Return(int(0, Ty::U32)),
        ),
        // After the first resume: the held local is used, and the cached one read and set.
        block(
            vec![
                Stmt::Assign(local(4), Rvalue::Use(copy(3))),
                Stmt::Assign(local(2), Rvalue::Use(copy(2))),
            ],
            Terminator::Goto(BlockId(4)),
        ),
        block(
            vec![Stmt::Assign(tag(), Rvalue::Use(int(2, Ty::U32)))],
            Terminator::Return(int(0, Ty::U32)),
        ),
        block(
            vec![],
            Terminator::Call {
                callee: Callee::Func(FuncId(0)),
                args: vec![copy(2)],
                dest: None,
                next: BlockId(6),
                unwind: None,
            },
        ),
        block(
            vec![Stmt::Assign(tag(), Rvalue::Use(int(DONE, Ty::U32)))],
            Terminator::Return(int(0, Ty::U32)),
        ),
        block(vec![], Terminator::Unreachable),
    ];
    let f = func(5, blocks);
    let (spilled, _) = super::analyse(&f, &[], &[]);
    assert!(spilled.get(3), "the held local is spilled");
    assert!(!spilled.get(2), "the local set at every poll is not");
}

/// A pointer to a dispatch-block local held across a suspension keeps the local spilled, and it
/// then shares bytes with no other spilled local (here one written after the first resume and
/// held across the second, which would otherwise reuse its bytes).
#[test]
fn a_pointer_kept_to_a_fresh_local_keeps_its_bytes_apart() {
    let deref3 = Place {
        local: Local(3),
        proj: [Proj::Deref(Ty::I64)].into(),
    };
    let blocks = vec![
        block(
            vec![Stmt::Assign(local(2), Rvalue::Use(int(0, Ty::I64)))],
            Terminator::Switch {
                value: Operand::Copy(tag()),
                cases: vec![(0, BlockId(1)), (1, BlockId(2)), (2, BlockId(3))],
                default: BlockId(4),
            },
        ),
        // The start: a pointer to the fresh local, then the first suspension.
        block(
            vec![
                Stmt::Assign(local(3), Rvalue::AddrOf(local(2))),
                Stmt::Assign(tag(), Rvalue::Use(int(1, Ty::U32))),
            ],
            Terminator::Return(int(0, Ty::U32)),
        ),
        // The first resume reads through it, then holds local 4 across the second suspension.
        block(
            vec![
                Stmt::Assign(local(5), Rvalue::Use(Operand::Copy(deref3.clone()))),
                Stmt::Assign(local(4), Rvalue::Use(int(9, Ty::I64))),
                Stmt::Assign(tag(), Rvalue::Use(int(2, Ty::U32))),
            ],
            Terminator::Return(int(0, Ty::U32)),
        ),
        // The second resume uses local 4.
        block(
            vec![
                Stmt::Assign(local(6), Rvalue::Use(copy(4))),
                Stmt::Assign(tag(), Rvalue::Use(int(DONE, Ty::U32))),
            ],
            Terminator::Return(int(0, Ty::U32)),
        ),
        block(vec![], Terminator::Unreachable),
    ];
    let f = func(7, blocks);
    let (spilled, interf) = super::analyse(&f, &[], &[]);
    assert!(spilled.get(3), "the pointer is spilled");
    assert!(
        spilled.get(2),
        "its pointee, set at every poll, is spilled too"
    );
    assert!(spilled.get(4), "the later held local is spilled");
    assert!(
        interf.conflict(2, 4),
        "the fresh local shares bytes with no other"
    );
    assert!(interf.conflict(4, 2));
    assert!(interf.conflict(2, 3));
}

/// The states of two calls awaited in turn in a loop (suspend.rs `await_child`): each is set up
/// by writing its tag (ctor.rs `init_state`), which starts it anew, so the two never hold a
/// value at once and share bytes. Without that kill, each would stay live around the loop's
/// back edge and they would interfere.
#[test]
fn the_states_of_two_awaits_in_a_loop_share_bytes() {
    let field = |l: usize, i: u32| Place {
        local: Local(l as u32),
        proj: [Proj::Field(i)].into(),
    };
    let start = |l: usize| Stmt::Assign(field(l, 0), Rvalue::Use(int(0, Ty::U32)));
    let read =
        |to: usize, l: usize| Stmt::Assign(local(to), Rvalue::Use(Operand::Copy(field(l, 1))));
    let suspend = |k: i128| Stmt::Assign(tag(), Rvalue::Use(int(k, Ty::U32)));
    let blocks = vec![
        block(
            vec![],
            Terminator::Switch {
                value: Operand::Copy(tag()),
                cases: vec![(0, BlockId(1)), (1, BlockId(2)), (2, BlockId(3))],
                default: BlockId(4),
            },
        ),
        // The start: the first call's state (local 2), awaited.
        block(
            vec![start(2), suspend(1)],
            Terminator::Return(int(0, Ty::U32)),
        ),
        // Its result, then the second call's state (local 3), awaited.
        block(
            vec![read(4, 2), start(3), suspend(2)],
            Terminator::Return(int(0, Ty::U32)),
        ),
        // Its result, then the first call again: the loop.
        block(
            vec![read(5, 3), start(2), suspend(1)],
            Terminator::Return(int(0, Ty::U32)),
        ),
        block(vec![], Terminator::Unreachable),
    ];
    let f = func(6, blocks);
    let (spilled, interf) = super::analyse(&f, &[], &[Local(2), Local(3)]);
    assert!(
        spilled.get(2) && spilled.get(3),
        "both states are held across an await"
    );
    assert!(!interf.conflict(2, 3), "they share bytes");
    let (spilled, interf) = super::analyse(&f, &[], &[]);
    assert!(spilled.get(2) && spilled.get(3));
    assert!(
        interf.conflict(2, 3),
        "without the kill, the loop keeps both live"
    );
}

/// A poll function that writes `k` locals and suspends; cancelled there, it uses them one by one
/// in a chain of blocks each of which goes on to the block before it, as the links that exits
/// share do (error_exits.rs).
fn cancelled_through_links(k: usize) -> Function {
    let first = (0..k).map(|i| Stmt::Assign(local(3 + i), Rvalue::Use(int(1, Ty::I64))));
    let end = BlockId(3);
    let mut blocks = vec![
        block(
            vec![],
            Terminator::Switch {
                value: Operand::Copy(tag()),
                cases: vec![(0, BlockId(1)), (1, BlockId(3 + k as u32))],
                default: BlockId(2),
            },
        ),
        block(
            first
                .chain([Stmt::Assign(tag(), Rvalue::Use(int(1, Ty::U32)))])
                .collect(),
            Terminator::Return(int(0, Ty::U32)),
        ),
        block(vec![], Terminator::Unreachable),
        block(
            vec![Stmt::Assign(tag(), Rvalue::Use(int(DONE, Ty::U32)))],
            Terminator::Return(int(0, Ty::U32)),
        ),
    ];
    for i in 0..k {
        blocks.push(block(
            vec![],
            Terminator::Call {
                callee: Callee::Func(FuncId(0)),
                args: vec![copy(3 + i)],
                dest: None,
                next: BlockId(end.0 + i as u32),
                unwind: None,
            },
        ));
    }
    func(3 + k, blocks)
}

#[test]
fn liveness_through_a_chain_of_links_visits_each_block_once() {
    let k = 200;
    let f = cancelled_through_links(k);
    LIVE_VISITS.with(|v| v.set(0));
    let (spilled, _) = super::analyse(&f, &[], &[]);
    let visits = LIVE_VISITS.with(|v| v.get());
    assert_eq!(spilled.iter().count(), k);
    assert!(
        visits <= 2 * f.blocks.len(),
        "{visits} visits of {} blocks",
        f.blocks.len()
    );
}
