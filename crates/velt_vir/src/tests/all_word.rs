//! The await word around an inline `Promise.all` child's first run (lower/async_fn/all.rs
//! `raise_await_word`, #4135): raised before the poll at the child's element, lowered after it,
//! and lowered in the pad of that poll too, so a panic in the child that `catchPanic` catches
//! later in the same task does not leave the word raised (std's `firstRun` catches inside).

use crate::vir::{self, BinOp, Const, Rvalue, Stmt, Ty};

/// A child that can panic, joined inline in a program that catches panics (so calls have pads).
const SRC: &str = "import { catchPanic } from \"velt/task\";\n\
    function boom(): number {\n  const a: number[] = [];\n  return a[3];\n}\n\
    async function first(): Promise<number> {\n  return boom();\n}\n\
    async function second(): Promise<number> {\n  await null;\n  return 2;\n}\n\
    async function both(): Promise<number> {\n\
    \x20 const r = await Promise.all([first(), second()]);\n  return r[1];\n}\n\
    async function main() {\n\
    \x20 try {\n    await catchPanic(() => both());\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\n";

/// Does block `b` change a `u32` by one with `op` (the word's `+ 1` / `- 1`)?
fn steps_word(b: &vir::BasicBlock, op: BinOp) -> bool {
    b.stmts.iter().any(|s| {
        matches!(s, Stmt::Assign(_, Rvalue::Binary(o, _, vir::Operand::Const(Const::Int(1), Ty::U32))) if *o == op)
    })
}

/// The blocks reachable from `start` along gotos, branches and call continuations.
fn reachable(f: &vir::Function, start: vir::BlockId) -> Vec<usize> {
    let mut seen = vec![false; f.blocks.len()];
    let mut work = vec![start.0 as usize];
    let mut out = vec![];
    while let Some(i) = work.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        out.push(i);
        work.extend(reachable_next(&f.blocks[i].term));
    }
    out
}

#[test]
fn a_join_childs_first_run_lowers_the_word_when_it_unwinds() {
    // A target whose calls get pads (Itanium unwinding; Windows x64 gives calls none).
    let target = "x86_64-unknown-linux-gnu";
    let p = super::std_src::check_src_for(SRC, Some(target));
    let opts = crate::LowerOptions {
        target: Some(target),
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    let first = (v.funcs.iter())
        .position(|f| f.is_poll && f.symbol.contains("5first"))
        .unwrap_or_else(|| panic!("no poll function of `first` in:\n{v}"));
    let both = (v.funcs.iter())
        .find(|f| f.is_poll && f.symbol.contains("4both"))
        .unwrap_or_else(|| panic!("no poll function of `both` in:\n{v}"));
    // The polls of `first`: its first run at its element, then those of the resume block.
    let mut pads = vec![];
    for b in &both.blocks {
        if let vir::Terminator::Call {
            callee: vir::Callee::Func(id),
            unwind,
            ..
        } = &b.term
        {
            if id.0 as usize == first {
                pads.extend(*unwind);
            }
        }
    }
    assert!(!pads.is_empty(), "a poll of `first` has a pad:\n{v}");
    // The first run's pad lowers the word again before the unwind goes on.
    assert!(
        pads.iter().any(|&pad| reachable(both, pad)
            .iter()
            .any(|&j| steps_word(&both.blocks[j], BinOp::Sub))),
        "the pad of `first`'s first run lowers the word:\n{v}"
    );
}

/// The functions of `v` whose symbol contains `name` and that call the `await` step's tick
/// (`schedAwaitTick`, or the runtime's `velt_rt_await_tick`).
fn ticks_in(v: &vir::Program, name: &str) -> usize {
    let tick = |c: &vir::Callee| match c {
        vir::Callee::Func(id) => v.funcs[id.0 as usize].symbol.contains("schedAwaitTick"),
        vir::Callee::Extern(id) => v.externs[id.0 as usize].symbol == "velt_rt_await_tick",
        _ => false,
    };
    (v.funcs.iter())
        .filter(|f| f.symbol.contains(name))
        .flat_map(|f| &f.blocks)
        .filter(|b| matches!(&b.term, vir::Terminator::Call { callee, .. } if tick(callee)))
        .count()
}

/// An inline join of async calls is the program's only way to raise the await word: the
/// children keep their steps, and the entry, only ever its task's root, takes none
/// (await_order.rs `entry_takes_no_steps`). A child that calls `main` makes the entry's poll
/// run inside another poll: then it keeps them.
#[test]
fn the_entry_root_takes_no_steps_beside_an_inline_join() {
    let child =
        "async function step(n: number): Promise<number> {\n  await null;\n  return n;\n}\n";
    let root = format!(
        "{child}async function main() {{\n  const r = await Promise.all([step(1), step(2)]);\n  \
         for (let i = 0; i < 3; i++) {{\n    await null;\n  }}\n  console.log(r[0] + r[1]);\n}}\n"
    );
    let v = super::lower_src(&root);
    assert!(
        ticks_in(&v, "4step$poll") > 0,
        "the child keeps its steps:\n{v}"
    );
    assert_eq!(
        ticks_in(&v, "_V4main$poll"),
        0,
        "the entry takes none:\n{v}"
    );
    let again = "async function step(n: number): Promise<number> {\n  await null;\n  \
         if (n < 0) await main();\n  return n;\n}\nasync function main() {\n  \
         const r = await Promise.all([step(1), step(-1)]);\n  await null;\n  \
         console.log(r[0] + r[1]);\n}\n";
    let v = super::lower_src(again);
    assert!(
        ticks_in(&v, "_V4main$poll") > 0,
        "a polled-again entry keeps them:\n{v}"
    );
}

/// Does the poll function of `name` change the await word by one with `op` anywhere?
fn poll_steps_word(v: &vir::Program, name: &str, op: BinOp) -> bool {
    let f = (v.funcs.iter())
        .find(|f| f.is_poll && f.symbol.contains(name))
        .unwrap_or_else(|| panic!("no poll function of `{name}` in:\n{v}"));
    f.blocks.iter().any(|b| steps_word(b, op))
}

/// A literal with an `await` in an element after the first keeps the lowering without the
/// raise: a child started before that `await` would wait there for the join's resume (#4224).
/// An `await` in the first element comes before any child, so that literal raises the word.
#[test]
fn an_await_in_a_later_element_raises_no_word() {
    let src = "async function f(n: number): Promise<number> {\n  await null;\n  return n;\n}\n\
        async function g(): Promise<number> {\n  return 5;\n}\n\
        async function later(): Promise<number> {\n\
        \x20 const r = await Promise.all([f(1), f(await g()), f(3)]);\n  return r[0];\n}\n\
        async function first(): Promise<number> {\n\
        \x20 const r = await Promise.all([f(await g()), f(2), f(3)]);\n  return r[0];\n}\n\
        async function main() {\n  console.log((await later()) + (await first()));\n}\n";
    let v = super::lower_src(src);
    assert!(
        !poll_steps_word(&v, "5later", BinOp::Add),
        "no raise with an await in a later element:\n{v}"
    );
    assert!(
        poll_steps_word(&v, "5first", BinOp::Add),
        "a raise with an await in the first element:\n{v}"
    );
    // Raised after the first element's `await`, so no way from the raise returns from the poll
    // (suspends) before the word is lowered: a raise kept across polls makes every later `await`
    // of the task take a step (await_order.rs `entry_takes_no_steps` relies on it too).
    let first = (v.funcs.iter())
        .find(|f| f.is_poll && f.symbol.contains("5first"))
        .unwrap();
    for (i, b) in first.blocks.iter().enumerate() {
        if !steps_word(b, BinOp::Add) {
            continue;
        }
        // A raise before the fused first polls sets a flag that the lowering after them tests
        // (all.rs `lower_word_if`): on a way from this raise the flag is set.
        let set: Vec<&vir::Place> = (b.stmts.iter())
            .filter_map(|s| match s {
                Stmt::Assign(p, Rvalue::Use(vir::Operand::Const(Const::Bool(true), _))) => Some(p),
                _ => None,
            })
            .collect();
        let mut seen = vec![false; first.blocks.len()];
        let mut work = vec![i];
        while let Some(j) = work.pop() {
            if std::mem::replace(&mut seen[j], true) {
                continue;
            }
            let blk = &first.blocks[j];
            if j != i && steps_word(blk, BinOp::Sub) {
                continue;
            }
            assert!(
                !matches!(blk.term, vir::Terminator::Return(_)),
                "the poll returns from the raise in block {i} without lowering the word:\n{v}"
            );
            match &blk.term {
                vir::Terminator::Branch {
                    cond: vir::Operand::Copy(p),
                    then,
                    ..
                } if set.contains(&p) => work.push(then.0 as usize),
                t => work.extend(reachable_next(t)),
            }
        }
    }
}

/// The blocks a terminator goes to next (not its pad).
fn reachable_next(t: &vir::Terminator) -> Vec<usize> {
    match t {
        vir::Terminator::Goto(b) => vec![b.0 as usize],
        vir::Terminator::Branch { then, els, .. } => vec![then.0 as usize, els.0 as usize],
        vir::Terminator::Switch { cases, default, .. } => (cases.iter())
            .map(|c| c.1 .0 as usize)
            .chain([default.0 as usize])
            .collect(),
        vir::Terminator::Call { next, .. } => vec![next.0 as usize],
        _ => vec![],
    }
}

/// The calls of `callee`'s poll function in the poll function of `name`, with their pads.
fn polls_of(v: &vir::Program, name: &str, callee: &str) -> Vec<Option<vir::BlockId>> {
    let f = (v.funcs.iter())
        .find(|f| f.is_poll && f.symbol.contains(name))
        .unwrap_or_else(|| panic!("no poll function of `{name}` in:\n{v}"));
    (f.blocks.iter())
        .filter_map(|b| match &b.term {
            vir::Terminator::Call {
                callee: vir::Callee::Func(id),
                unwind,
                ..
            } if v.funcs[id.0 as usize].symbol.contains(callee) => Some(*unwind),
            _ => None,
        })
        .collect()
}

/// Later elements that only make their children (calls on literals and variables) leave the
/// first polls to the resume's code: one poll of each child, which LLVM inlines as before
/// #4135 (#4194). A later element that runs code keeps the first poll at the element, and
/// that poll's pad lowers the word too.
#[test]
fn plain_later_elements_poll_each_child_once() {
    let target = "x86_64-unknown-linux-gnu";
    let src = "import { catchPanic } from \"velt/task\";\n\
        function boom(): number {\n  const a: number[] = [];\n  return a[3];\n}\n\
        async function first(): Promise<number> {\n  return boom();\n}\n\
        async function step(n: number): Promise<number> {\n  await null;\n  return n;\n}\n\
        function two(): number {\n  return 2;\n}\n\
        async function plain(): Promise<number> {\n  const k = 2;\n\
        \x20 const r = await Promise.all([step(1), step(k)]);\n  return r[0] + r[1];\n}\n\
        async function runs(): Promise<number> {\n\
        \x20 const r = await Promise.all([first(), step(two())]);\n  return r[0] + r[1];\n}\n\
        async function main() {\n  console.log(await plain());\n\
        \x20 try {\n    await catchPanic(() => runs());\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\n";
    let p = super::std_src::check_src_for(src, Some(target));
    let opts = crate::LowerOptions {
        target: Some(target),
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    assert_eq!(
        polls_of(&v, "5plain", "4step$poll").len(),
        2,
        "one poll of each of the two children:\n{v}"
    );
    assert!(
        poll_steps_word(&v, "5plain", BinOp::Add),
        "the fused first polls still raise the word:\n{v}"
    );
    assert_eq!(
        polls_of(&v, "4runs", "5first$poll").len(),
        2,
        "a later element that runs code: the first child's first poll at its element:\n{v}"
    );
    let runs = (v.funcs.iter())
        .find(|f| f.is_poll && f.symbol.contains("4runs"))
        .unwrap();
    let pads = polls_of(&v, "4runs", "5first$poll");
    assert!(
        pads.iter().flatten().any(|&pad| reachable(runs, pad)
            .iter()
            .any(|&j| steps_word(&runs.blocks[j], BinOp::Sub))),
        "a pad of the first child's polls lowers the word:\n{v}"
    );
}
