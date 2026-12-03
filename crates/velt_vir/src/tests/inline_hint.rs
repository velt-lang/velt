//! The call-site hint of an inline `Promise.all` (lower/async_fn/all.rs `poll_unless_done`,
//! #4304): the parent's poll calls each child's poll at its element and at the join, and hints
//! those calls (`vir::Function::inline_calls`), as the one call it made before the element
//! started the child was inlined. Awaiting the same function outside a join hints nothing.

use crate::vir::{self, Callee, Terminator};

/// Lower `src` for x86-64 Linux, verified.
fn lower(src: &str) -> vir::Program {
    let target = "x86_64-unknown-linux-gnu";
    let p = super::std_src::check_src_for(src, Some(target));
    let opts = crate::LowerOptions {
        target: Some(target),
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    v
}

/// The poll function whose symbol contains `name`.
fn poll<'p>(v: &'p vir::Program, name: &str) -> (vir::FuncId, &'p vir::Function) {
    let i = (v.funcs.iter())
        .position(|f| f.is_poll && f.symbol.contains(name))
        .unwrap_or_else(|| panic!("no poll function of `{name}` in:\n{v}"));
    (vir::FuncId(i as u32), &v.funcs[i])
}

/// How many direct calls of `callee` `f` makes.
fn calls(f: &vir::Function, callee: vir::FuncId) -> usize {
    (f.blocks.iter())
        .filter(
            |b| matches!(b.term, Terminator::Call { callee: Callee::Func(g), .. } if g == callee),
        )
        .count()
}

const STEP: &str = "async function step(n: number): Promise<number> {\n\
    \x20 await null;\n  return n;\n}\n";

#[test]
fn an_inline_join_hints_its_child_polls() {
    let src = format!(
        "{STEP}async function main() {{\n\
         \x20 const r = await Promise.all([step(1), step(2)]);\n\
         \x20 console.log(r[0] + r[1]);\n}}\n"
    );
    let v = lower(&src);
    let (step, _) = poll(&v, "4step");
    let (_, main) = poll(&v, "4main");
    // Both children's polls, at their elements and at the join.
    assert_eq!(calls(main, step), 4, "{v}");
    assert_eq!(main.inline_calls, [step], "{v}");
    // Nothing else carries a hint.
    let hinting = v
        .funcs
        .iter()
        .filter(|f| !f.inline_calls.is_empty())
        .count();
    assert_eq!(hinting, 1);
}

#[test]
fn an_await_outside_a_join_hints_nothing() {
    let src = format!(
        "{STEP}async function main() {{\n\
         \x20 const a = await step(1);\n  const b = await step(2);\n\
         \x20 console.log(a + b);\n}}\n"
    );
    let v = lower(&src);
    let (step, _) = poll(&v, "4step");
    let (_, main) = poll(&v, "4main");
    assert!(calls(main, step) > 0, "{v}");
    assert!(v.funcs.iter().all(|f| f.inline_calls.is_empty()), "{v}");
}
