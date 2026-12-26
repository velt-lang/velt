//! What the interference of a long function costs.

use super::super::overlap::UNITS;
use super::*;

/// `n` awaits one after another, each with a local of its own held across it, and `m` statements on
/// a scratch local before each: a long `async` function of requests and answers.
fn many_awaits(n: usize, m: usize) -> Function {
    // Locals: 0 state, 1 cx, 2 a scratch local, then x_i = 3 + i.
    let first = |i: usize| BlockId(1 + 2 * i as u32);
    let end = BlockId(1 + 2 * n as u32);
    let unreachable = BlockId(end.0 + 1);
    let mut blocks = vec![block(
        vec![],
        Terminator::Switch {
            value: Operand::Copy(tag()),
            cases: (0..=n)
                .map(|i| (i as i128, if i == n { end } else { first(i) }))
                .collect(),
            default: unreachable,
        },
    )];
    // Resumed after await i - 1: reads its local, sets the next one.
    let read = |i: usize| Stmt::Assign(local(2), Rvalue::Use(copy(3 + i)));
    for i in 0..n {
        let mut stmts: Vec<Stmt> = i.checked_sub(1).map(read).into_iter().collect();
        stmts.extend((0..m).map(|j| Stmt::Assign(local(2), Rvalue::Use(int(j as i128, Ty::I64)))));
        stmts.push(Stmt::Assign(local(3 + i), Rvalue::Use(copy(2))));
        blocks.push(block(stmts, Terminator::Goto(BlockId(first(i).0 + 1))));
        blocks.push(block(
            vec![Stmt::Assign(
                tag(),
                Rvalue::Use(int(i as i128 + 1, Ty::U32)),
            )],
            Terminator::Return(int(0, Ty::U32)),
        ));
    }
    blocks.push(block(
        vec![
            read(n - 1),
            Stmt::Assign(tag(), Rvalue::Use(int(DONE, Ty::U32))),
        ],
        Terminator::Return(int(0, Ty::U32)),
    ));
    blocks.push(block(vec![], Terminator::Unreachable));
    func(3 + n, blocks)
}

/// The sets of the interference are made only for statements that touch a spilled local, which few
/// do: they were most of its work, and that a fifth of lowering a server.
#[test]
fn statements_that_touch_no_spilled_local_get_no_sets() {
    let units = |m: usize| {
        let f = many_awaits(50, m);
        UNITS.with(|u| u.set(0));
        let (spilled, _) = super::super::analyse(&f, &[], &[]);
        assert_eq!(spilled.iter().count(), 50);
        (UNITS.with(|u| u.get()), f.blocks.len())
    };
    let (few, blocks) = units(1);
    // A block's terminator, and the write and the read of each local held.
    assert!(few <= blocks + 2 * 50, "{few} units of {blocks} blocks");
    assert_eq!(units(100).0, few, "100 statements before each await");
}

/// Many awaits in one function cost no more than its blocks times the words of a set of the locals
/// held, and each row of the table grows once per local held with it.
#[test]
fn many_awaits_with_a_local_each_grow_with_the_words_of_a_set() {
    let work = |n: usize| {
        ROW_UNIONS.with(|r| r.set(0));
        let (words, spilled) = analysis_work(&many_awaits(n, 10));
        assert_eq!(spilled.len(), n);
        (words, ROW_UNIONS.with(|r| r.get()))
    };
    let ((small, rows), (large, rows4)) = (work(100), work(400));
    let words = |n: usize| n.div_ceil(64);
    let bound = 4 * words(400) / words(100) + 2;
    assert!(large <= bound * small, "work grew {large} / {small}");
    assert!(rows4 <= 5 * rows, "rows grew {rows4} / {rows}");
}
