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
        match &f.blocks[i].term {
            vir::Terminator::Goto(t) => work.push(t.0 as usize),
            vir::Terminator::Branch { then, els, .. } => {
                work.extend([then.0 as usize, els.0 as usize]);
            }
            vir::Terminator::Switch { cases, default, .. } => {
                work.extend(cases.iter().map(|c| c.1 .0 as usize));
                work.push(default.0 as usize);
            }
            vir::Terminator::Call { next, .. } => work.push(next.0 as usize),
            _ => {}
        }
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
