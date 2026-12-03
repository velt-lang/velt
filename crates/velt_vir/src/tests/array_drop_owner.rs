//! An array's drop tests for an owner of its buffer only in a program that makes an array with
//! one (`addressArrayOwned`, `Boxing::array_owners`, #4107): elsewhere it frees a buffer of
//! nonzero capacity and calls nothing else, so LLVM can pair it with the allocation.

use super::{lower_src, run_src};
use crate::vir::{Callee, Program, Terminator};

/// Arrays made, grown, copied and dropped, none with an owner.
const SRC: &str = "function sum(xs: number[]): number {\n  let n = 0;\n  \
                   for (const x of xs) {\n    n += x;\n  }\n  return n;\n}\n\n\
                   function main() {\n  let total = 0;\n  for (let i = 0; i < 3; i++) {\n    \
                   const q: number[] = [];\n    q.push(i);\n    q.push(i + 1);\n    \
                   const r = q.slice(0);\n    total += sum(q) + sum(r);\n  }\n  \
                   console.log(total);\n}\n";

/// Does `p` call `sym` anywhere (or define it)?
fn mentions(p: &Program, sym: &str) -> bool {
    p.funcs.iter().any(|f| {
        f.symbol == sym
            || f.blocks.iter().any(|b| match &b.term {
                Terminator::Call {
                    callee: Callee::Func(id),
                    ..
                } => p.funcs[id.0 as usize].symbol == sym,
                _ => false,
            })
    })
}

#[test]
fn a_program_without_array_owners_drops_arrays_without_the_owner_test() {
    let v = lower_src(SRC);
    assert!(
        !mentions(&v, "_Garray_owner_drop"),
        "an array drop calls the owner's function in a program that makes no owned array:\n{v}"
    );
    let out = run_src(SRC);
    assert_eq!(out.stdout, "18\n");
}
