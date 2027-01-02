//! A frozen test that another test of the same object dominates reads that one's bit
//! (`frozen_tests.rs`, #3513).
//!
//! A test of `p`'s mark that an earlier test of `p` dominates reads the same bit when nothing on
//! a way from the earlier test to it sets a mark ([`stmts_mark`], [`term_keeps`]) or assigns `p`:
//! it copies the earlier test's local. Where the first test of such a chain has an error branch
//! that can't lead to a later test, that later test is reached only with the bit clear, so its
//! own error branch goes too (`simplify_cfg` removes it). Consecutive writes of one array
//! (`xs.push(a); xs.push(b); xs[0] = c`) then test it once and keep one error path.
//!
//! The work is about linear in the function: one walk of the dominator tree finds each test's
//! nearest dominating test of the same object (a scoped map from object to test), the way from
//! one to the other is searched backward from the later test and stops at the earlier one's
//! block, and a budget of block visits proportional to the function's size bounds the searches
//! together; past it, the remaining tests keep their own reads.

use velt_vir::vir::{
    BinOp, BlockId, Const, Function, Local, Operand, Place, Rvalue, Stmt, Terminator,
};

use crate::frozen_tests::{assignments, find_tests, stmts_mark, term_keeps, Test};
use crate::map_probe::region::{predecessors, Dominators};

/// Block visits the searches of one function may make, per block of it.
const VISITS_PER_BLOCK: usize = 16;

/// Make each test that a test of the same object dominates read that one's bit (module docs);
/// returns whether anything changed. `keeps`: per function of the program, whether a call of it
/// keeps every mark (`frozen_tests::mark_keeping`).
pub(crate) fn reuse(keeps: &[bool], func: &mut Function) -> bool {
    let tests = find_tests(func);
    if tests.len() < 2 {
        return false;
    }
    let n = func.blocks.len();
    let preds = predecessors(func);
    let doms = Dominators::new(func, &preds);
    let defs = assignments(func);
    // The locals each test writes, assigned once (the reused one must hold its value).
    let mut once = vec![0u32; func.locals.len()];
    for block in &func.blocks {
        for stmt in &block.stmts {
            if let Stmt::Assign(place, _) = stmt {
                once[place.local.0 as usize] += 1;
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            once[d.local.0 as usize] += 1;
        }
    }
    let once = |func: &Function, t: &Test| match &func.blocks[t.block].stmts[t.stmt] {
        Stmt::Assign(place, _) if place.proj.is_empty() && once[place.local.0 as usize] == 1 => {
            Some(place.local)
        }
        _ => None,
    };
    // Each test's error branch, read before any test changes: the first test of a chain keeps
    // its own, and the chain's later tests compare against it.
    let fails: Vec<Option<usize>> = (tests.iter())
        .map(|t| guard_branch(func, t).map(|(f, _)| f))
        .collect();
    let mut cx = Walk {
        keeps,
        defs: &defs,
        preds: &preds,
        budget: VISITS_PER_BLOCK.saturating_mul(n.max(1)),
        seen: vec![0; n],
        stamp: 0,
    };
    let mut changed = false;
    // `root[j]`: the test whose bit test `j` reads (itself when it keeps its own read).
    let mut root: Vec<usize> = (0..tests.len()).collect();
    for (i, j) in nearest_pairs(&tests, &doms, n) {
        let (t1, t2) = (&tests[i], &tests[j]);
        // The chain's first test's local: `t1` reads the same bit.
        let (Some(x1), true) = (once(func, &tests[root[i]]), once(func, t2).is_some()) else {
            continue;
        };
        if defs[t2.object.0 as usize].contains(&usize::MAX) || !cx.quiet_between(func, t1, t2) {
            continue;
        }
        if let Stmt::Assign(_, rv) = &mut func.blocks[t2.block].stmts[t2.stmt] {
            *rv = Rvalue::Use(Operand::Copy(Place::local(x1)));
            changed = true;
        }
        root[j] = root[i];
        // Where the chain's first error branch can't lead here, this test is reached only with
        // the bit clear: its own error path goes.
        let Some(fail) = fails[root[j]] else {
            continue;
        };
        if let (Some((_, clear)), Some(false)) =
            (guard_branch(func, t2), cx.reaches(func, fail, t2.block))
        {
            func.blocks[t2.block].term = Terminator::Goto(BlockId(clear as u32));
        }
    }
    changed
}

/// `(i, j)` for each test `j` whose nearest dominating test of the same object is `i`, in an
/// order where every `i` comes before the pairs it ends: a walk of the dominator tree with a
/// scoped map from object to its latest test.
fn nearest_pairs(tests: &[Test], doms: &Dominators, n: usize) -> Vec<(usize, usize)> {
    let mut by_block: Vec<Vec<usize>> = vec![vec![]; n];
    for (k, t) in tests.iter().enumerate() {
        by_block[t.block].push(k);
    }
    for list in &mut by_block {
        list.sort_by_key(|&k| tests[k].stmt);
    }
    let mut children: Vec<Vec<usize>> = vec![vec![]; n];
    let mut roots = vec![];
    for b in 0..n {
        match doms.idom(b) {
            Some(d) if d != b => children[d].push(b),
            Some(_) => roots.push(b),
            None => {}
        }
    }
    let mut latest: rustc_hash::FxHashMap<Local, usize> = Default::default();
    let mut pairs = vec![];
    // (block, leaving): entering a block records its tests; leaving it undoes them.
    let mut undo: Vec<(Local, Option<usize>)> = vec![];
    let mut marks: Vec<usize> = vec![];
    let mut work: Vec<(usize, bool)> = roots.into_iter().rev().map(|b| (b, false)).collect();
    while let Some((b, left)) = work.pop() {
        if left {
            let mark = marks.pop().unwrap_or(0);
            while undo.len() > mark {
                let (object, prev) = undo.pop().expect("ICE: undo stack");
                match prev {
                    Some(k) => latest.insert(object, k),
                    None => latest.remove(&object),
                };
            }
            continue;
        }
        marks.push(undo.len());
        for &k in &by_block[b] {
            let object = tests[k].object;
            let prev = latest.insert(object, k);
            if let Some(i) = prev {
                pairs.push((i, k));
            }
            undo.push((object, prev));
        }
        work.push((b, true));
        work.extend(children[b].iter().rev().map(|&c| (c, false)));
    }
    pairs
}

/// The searches of one function, sharing a budget of block visits.
struct Walk<'a> {
    keeps: &'a [bool],
    defs: &'a [Vec<usize>],
    preds: &'a [Vec<usize>],
    budget: usize,
    /// Per block, the search that last visited it (`stamp`).
    seen: Vec<u32>,
    stamp: u32,
}

impl Walk<'_> {
    /// Does nothing on a way from test `t1` to test `t2` (which `t1` dominates) set a mark or
    /// assign `t2`'s object? `false` too once the budget is spent.
    fn quiet_between(&mut self, func: &Function, t1: &Test, t2: &Test) -> bool {
        let p = t2.object.0 as usize;
        let assigns = |b: usize| self.defs[p].binary_search(&b).is_ok();
        let block_quiet = |w: &Self, b: usize, from: usize, to: usize| {
            let block = &func.blocks[b];
            !stmts_mark(&block.stmts, from, to)
                && (to != usize::MAX || term_keeps(w.keeps, &block.term))
        };
        if t1.block == t2.block && t1.stmt < t2.stmt {
            return block_quiet(self, t1.block, t1.stmt + 1, t2.stmt) && !assigns(t1.block);
        }
        // The rest of `t1`'s block and the start of `t2`'s; then every block that reaches `t2`'s
        // without passing `t1`'s (a way from the latest run of `t1` to `t2`), taken whole.
        if !block_quiet(self, t1.block, t1.stmt + 1, usize::MAX)
            || !block_quiet(self, t2.block, 0, t2.stmt)
            || assigns(t1.block)
            || assigns(t2.block)
        {
            return false;
        }
        self.stamp += 1;
        let mut work: Vec<usize> = self.preds[t2.block].clone();
        while let Some(b) = work.pop() {
            if b == t1.block || std::mem::replace(&mut self.seen[b], self.stamp) == self.stamp {
                continue;
            }
            if self.budget == 0 {
                return false;
            }
            self.budget -= 1;
            if !block_quiet(self, b, 0, usize::MAX) || assigns(b) {
                return false;
            }
            work.extend(self.preds[b].iter().copied());
        }
        true
    }

    /// Can block `to` be reached from block `from` (`from` itself included)? `None` once the
    /// budget is spent.
    fn reaches(&mut self, func: &Function, from: usize, to: usize) -> Option<bool> {
        self.stamp += 1;
        let mut work = vec![from];
        while let Some(b) = work.pop() {
            if b == to {
                return Some(true);
            }
            if b >= func.blocks.len()
                || std::mem::replace(&mut self.seen[b], self.stamp) == self.stamp
            {
                continue;
            }
            if self.budget == 0 {
                return None;
            }
            self.budget -= 1;
            work.extend(
                crate::visit::successors(&func.blocks[b].term)
                    .into_iter()
                    .map(|x| x.0 as usize),
            );
        }
        Some(false)
    }
}

/// The test `t`'s branch: `c = ne x, 0` after it in its block and the block's terminator
/// `branch c, frozen, clear`, as velt_vir's guard lowers it; `(frozen, clear)`.
fn guard_branch(func: &Function, t: &Test) -> Option<(usize, usize)> {
    let block = &func.blocks[t.block];
    let Stmt::Assign(xp, _) = &block.stmts[t.stmt] else {
        return None;
    };
    let Terminator::Branch {
        cond: Operand::Copy(c),
        then,
        els,
    } = &block.term
    else {
        return None;
    };
    let tested = block.stmts[t.stmt + 1..].iter().any(|s| {
        matches!(s, Stmt::Assign(d, Rvalue::Binary(BinOp::Ne, Operand::Copy(x), Operand::Const(Const::ZERO, _)))
            if d == c && x == xp)
    });
    // Nothing else assigns `c` after the comparison.
    let last = block.stmts[t.stmt + 1..]
        .iter()
        .rev()
        .find(|s| matches!(s, Stmt::Assign(d, _) if d.local == c.local));
    let compares = matches!(
        last,
        Some(Stmt::Assign(_, Rvalue::Binary(BinOp::Ne, Operand::Copy(x), _))) if x == xp
    );
    (tested && compares && c.proj.is_empty() && then != els)
        .then_some((then.0 as usize, els.0 as usize))
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::{BasicBlock, Linkage, LocalDecl, Proj, Ty};

    /// `objects` pointers (params `0..objects`) tested `n` times in turn, each test in its own
    /// block with velt_vir's guard shape (`branch (ne bit, 0), fail, next`; the fail block never
    /// returns).
    fn chain(n: usize, objects: usize) -> Function {
        let mut f = Function::new(
            "g".to_string(),
            vec![Ty::Ptr; objects],
            Ty::Unit,
            Linkage::Internal,
        );
        let c = |v: i128, t: Ty| Operand::Const(Const::int(v), t);
        let cp = |l: usize| Operand::Copy(Place::local(Local(l as u32)));
        let mut blocks = vec![];
        for k in 0..n {
            // _q, _bit, _c of test k: locals after the params, three per test.
            let (q, bit, cond) = (objects + 3 * k, objects + 1 + 3 * k, objects + 2 + 3 * k);
            for ty in [Ty::Ptr, Ty::U64, Ty::Bool] {
                f.locals.push(LocalDecl::new(ty, None));
            }
            let at = |l: usize| Place::local(Local(l as u32));
            blocks.push(BasicBlock {
                stmts: vec![
                    Stmt::Assign(
                        at(q),
                        Rvalue::Binary(BinOp::PtrAdd, cp(k % objects), c(-8, Ty::I64)),
                    ),
                    Stmt::Assign(
                        at(bit),
                        Rvalue::Binary(
                            BinOp::BitAnd,
                            Operand::Copy(Place {
                                local: Local(q as u32),
                                proj: [Proj::Deref(Ty::U64)].into(),
                            }),
                            c(crate::frozen_tests::RC_FROZEN, Ty::U64),
                        ),
                    ),
                    Stmt::Assign(at(cond), Rvalue::Binary(BinOp::Ne, cp(bit), c(0, Ty::U64))),
                ],
                // Blocks 2k (the test) and 2k + 1 (its error).
                term: Terminator::Branch {
                    cond: cp(cond),
                    then: BlockId(2 * k as u32 + 1),
                    els: BlockId(2 * k as u32 + 2),
                },
            });
            blocks.push(BasicBlock {
                stmts: vec![],
                term: Terminator::Unreachable,
            });
        }
        blocks.push(BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        });
        f.blocks = blocks;
        f
    }

    /// A long run of writes of one array tests it once: every later test reads the first one's
    /// bit and loses its error branch, the first keeps its own (and the walk is about linear).
    #[test]
    fn a_run_of_tests_of_one_object_reads_the_first_bit_once() {
        let n = 3000;
        let mut f = chain(n, 1);
        assert!(reuse(&[], &mut f));
        assert!(matches!(f.blocks[0].term, Terminator::Branch { .. }));
        for k in 1..n {
            let b = &f.blocks[2 * k];
            assert!(
                matches!(&b.stmts[1], Stmt::Assign(_, Rvalue::Use(Operand::Copy(p))) if p.local == Local(2)),
                "test {k} reads its own bit"
            );
            assert_eq!(
                b.term,
                Terminator::Goto(BlockId(2 * k as u32 + 2)),
                "test {k}"
            );
        }
    }

    #[test]
    fn interleaved_tests_of_two_objects_read_each_ones_first_bit() {
        let mut f = chain(6, 2);
        assert!(reuse(&[], &mut f));
        for k in 2..6 {
            // The first tests' bits: locals 3 (of param 0) and 6 (of param 1).
            let first = 3 + 3 * (k % 2);
            let b = &f.blocks[2 * k];
            assert!(
                matches!(&b.stmts[1], Stmt::Assign(_, Rvalue::Use(Operand::Copy(p))) if p.local.0 as usize == first),
                "test {k}: {:?}",
                b.stmts[1]
            );
        }
        assert!(matches!(f.blocks[2].term, Terminator::Branch { .. }));
    }
    /// Two tests of `p` (param 0): the first in bb0, the second in bb3, with velt_vir's guard
    /// shape (their error blocks bb1 and bb4 never return), and between them bb2, whose
    /// statements are `between`, and with `side` a diamond bb2 -> {bb5, bb2'} where bb5 holds
    /// `side`'s statements and, with `back`, jumps back to bb2 (a loop) before going on to bb3.
    fn between(between: Vec<Stmt>, side: Option<(Vec<Stmt>, bool)>) -> Function {
        let mut f = Function::new(
            "g".to_string(),
            vec![Ty::Ptr, Ty::Bool],
            Ty::Unit,
            Linkage::Internal,
        );
        // _2 q1, _3 bit1, _4 c1, _5 q2, _6 bit2, _7 c2, _8 scratch
        for ty in [
            Ty::Ptr,
            Ty::U64,
            Ty::Bool,
            Ty::Ptr,
            Ty::U64,
            Ty::Bool,
            Ty::U64,
        ] {
            f.locals.push(LocalDecl::new(ty, None));
        }
        let c = |v: i128, t: Ty| Operand::Const(Const::int(v), t);
        let cp = |l: u32| Operand::Copy(Place::local(Local(l)));
        let test = |q: u32, bit: u32, cond: u32| {
            vec![
                Stmt::Assign(
                    Place::local(Local(q)),
                    Rvalue::Binary(BinOp::PtrAdd, cp(0), c(-8, Ty::I64)),
                ),
                Stmt::Assign(
                    Place::local(Local(bit)),
                    Rvalue::Binary(
                        BinOp::BitAnd,
                        Operand::Copy(Place {
                            local: Local(q),
                            proj: [Proj::Deref(Ty::U64)].into(),
                        }),
                        c(crate::frozen_tests::RC_FROZEN, Ty::U64),
                    ),
                ),
                Stmt::Assign(
                    Place::local(Local(cond)),
                    Rvalue::Binary(BinOp::Ne, cp(bit), c(0, Ty::U64)),
                ),
            ]
        };
        let guard = |cond: u32, fail: u32, next: u32| Terminator::Branch {
            cond: cp(cond),
            then: BlockId(fail),
            els: BlockId(next),
        };
        let never = || BasicBlock {
            stmts: vec![],
            term: Terminator::Unreachable,
        };
        let (bb2_term, bb5) = match side {
            None => (Terminator::Goto(BlockId(3)), None),
            Some((stmts, back)) => (
                Terminator::Branch {
                    cond: cp(1),
                    then: BlockId(5),
                    els: BlockId(3),
                },
                Some(BasicBlock {
                    stmts,
                    term: Terminator::Goto(BlockId(if back { 2 } else { 3 })),
                }),
            ),
        };
        f.blocks = vec![
            BasicBlock {
                stmts: test(2, 3, 4),
                term: guard(4, 1, 2),
            },
            never(),
            BasicBlock {
                stmts: between,
                term: bb2_term,
            },
            BasicBlock {
                stmts: test(5, 6, 7),
                term: guard(7, 4, 6),
            },
            never(),
        ];
        f.blocks.extend(bb5);
        f.blocks.push(BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        });
        // Without a side block, bb5 is the return.
        if f.blocks.len() == 6 {
            if let Terminator::Branch { els, .. } = &mut f.blocks[3].term {
                *els = BlockId(5);
            }
        }
        f
    }

    /// Does the second test read the first one's bit?
    fn reads_first(f: &Function) -> bool {
        matches!(&f.blocks[3].stmts[1], Stmt::Assign(_, Rvalue::Use(Operand::Copy(p))) if p.local == Local(3))
    }

    /// A mark set by a computed bit (the transfer glue's `bitor (*count), bit`).
    fn copied_mark() -> Stmt {
        Stmt::Assign(
            Place::local(Local(8)),
            Rvalue::Binary(
                BinOp::BitOr,
                Operand::Copy(Place {
                    local: Local(2),
                    proj: [Proj::Deref(Ty::U64)].into(),
                }),
                Operand::Copy(Place::local(Local(8))),
            ),
        )
    }

    #[test]
    fn plain_blocks_between_let_the_second_test_read_the_first() {
        let mut f = between(vec![], None);
        assert!(reuse(&[], &mut f));
        assert!(reads_first(&f));
        assert_eq!(f.blocks[3].term, Terminator::Goto(BlockId(5)));
    }

    #[test]
    fn the_object_assigned_between_keeps_the_second_test() {
        let assign = Stmt::Assign(
            Place::local(Local(0)),
            Rvalue::Use(Operand::Copy(Place::local(Local(2)))),
        );
        let mut f = between(vec![assign], None);
        assert!(!reuse(&[], &mut f));
        assert!(!reads_first(&f));
    }

    #[test]
    fn a_mark_set_from_a_copied_bit_keeps_the_second_test() {
        let mut f = between(vec![copied_mark()], None);
        assert!(!reuse(&[], &mut f));
        assert!(!reads_first(&f));
    }

    #[test]
    fn a_mark_set_on_a_side_way_or_a_loop_between_keeps_the_second_test() {
        for back in [false, true] {
            let mut f = between(vec![], Some((vec![copied_mark()], back)));
            assert!(!reuse(&[], &mut f), "back edge: {back}");
            assert!(!reads_first(&f));
            // The same shape without the mark reads the first bit.
            let mut f = between(vec![], Some((vec![], back)));
            assert!(reuse(&[], &mut f), "back edge: {back}");
            assert!(reads_first(&f));
        }
    }

    /// The first test's error path leads to the second (a `catch` there): the second keeps its
    /// own error branch, reading the first one's bit.
    #[test]
    fn an_error_path_that_reaches_the_second_test_keeps_its_branch() {
        let mut f = between(vec![], None);
        f.blocks[1].term = Terminator::Goto(BlockId(3));
        assert!(reuse(&[], &mut f));
        assert!(reads_first(&f));
        assert!(matches!(f.blocks[3].term, Terminator::Branch { .. }));
    }
    /// Two tests of `p` (param 0) in one block, with `mid` between them.
    fn same_block(mid: Vec<Stmt>) -> Function {
        let mut f = Function::new("g".to_string(), vec![Ty::Ptr], Ty::Unit, Linkage::Internal);
        // _1 q1, _2 bit1, _3 q2, _4 bit2, _5 scratch
        for ty in [Ty::Ptr, Ty::U64, Ty::Ptr, Ty::U64, Ty::U64] {
            f.locals.push(LocalDecl::new(ty, None));
        }
        let c = |v: i128, t: Ty| Operand::Const(Const::int(v), t);
        let cp = |l: u32| Operand::Copy(Place::local(Local(l)));
        let test = |q: u32, bit: u32| {
            [
                Stmt::Assign(
                    Place::local(Local(q)),
                    Rvalue::Binary(BinOp::PtrAdd, cp(0), c(-8, Ty::I64)),
                ),
                Stmt::Assign(
                    Place::local(Local(bit)),
                    Rvalue::Binary(
                        BinOp::BitAnd,
                        Operand::Copy(Place {
                            local: Local(q),
                            proj: [Proj::Deref(Ty::U64)].into(),
                        }),
                        c(crate::frozen_tests::RC_FROZEN, Ty::U64),
                    ),
                ),
            ]
        };
        let mut stmts = test(1, 2).to_vec();
        stmts.extend(mid);
        stmts.extend(test(3, 4));
        f.blocks = vec![BasicBlock {
            stmts,
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        }];
        f
    }

    #[test]
    fn a_mark_set_between_two_tests_of_one_block_keeps_the_second() {
        let reads_first = |f: &Function, at: usize| matches!(&f.blocks[0].stmts[at], Stmt::Assign(_, Rvalue::Use(Operand::Copy(p))) if p.local == Local(2));
        let mut f = same_block(vec![]);
        assert!(reuse(&[], &mut f));
        assert!(reads_first(&f, 3));
        let mark = Stmt::Assign(
            Place::local(Local(5)),
            Rvalue::Binary(
                BinOp::BitOr,
                Operand::Copy(Place::local(Local(5))),
                Operand::Const(Const::int(crate::frozen_tests::RC_FROZEN), Ty::U64),
            ),
        );
        let mut f = same_block(vec![mark]);
        assert!(!reuse(&[], &mut f));
        assert!(!reads_first(&f, 4));
    }

    /// The first test's local assigned again between: it no longer holds the bit, so the second
    /// test keeps its own read.
    #[test]
    fn a_first_bit_assigned_again_keeps_the_second_test() {
        let again = Stmt::Assign(
            Place::local(Local(3)),
            Rvalue::Use(Operand::Const(Const::int(0), Ty::U64)),
        );
        let mut f = between(vec![again], None);
        assert!(!reuse(&[], &mut f));
        assert!(!reads_first(&f));
    }
}
