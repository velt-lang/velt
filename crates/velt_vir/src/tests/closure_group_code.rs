//! A function value is `{ code, env }` whose code takes the env as its first param (closure.rs).
//! A recursive closure group without captures (a recursive arrow constant in a body, #750;
//! nested functions calling themselves or each other, made closure constants for their identity)
//! has members whose code takes no env: a member made inside the group is the value of a
//! closure without captures, the env-ignoring thunk its code (`closure_sibling`). With the
//! member's own code, the call passed an env it doesn't take, which WebAssembly traps on (an
//! indirect call of another function type) and native code happened to ignore.

use super::lower_src;
use crate::vir::{self, Const, Operand, Rvalue, Stmt, Ty};

/// Every `{ code, env }` built in `p` whose code is a known function: (builder, code) of those
/// whose code takes no pointer first (no env param).
fn codes_without_env(p: &vir::Program) -> Vec<(String, String)> {
    let mut bad = vec![];
    for f in &p.funcs {
        for b in &f.blocks {
            for s in &b.stmts {
                let Stmt::Assign(_, Rvalue::Aggregate(a, ops)) = s else {
                    continue;
                };
                let Some(Operand::Const(Const::Func(code), _)) = ops.first() else {
                    continue;
                };
                if p.agg(*a).name != "closure" || ops.len() != 2 {
                    continue;
                }
                let code = p.func(*code);
                if code.params.first() != Some(&Ty::Ptr) {
                    bad.push((f.symbol.clone(), code.symbol.clone()));
                }
            }
        }
    }
    bad
}

#[test]
fn recursive_arrow_without_captures_is_made_with_its_thunk() {
    let p = lower_src(
        "function main() {\n  \
         const fib = (n: number): number => (n < 2 ? n : fib(n - 1) + fib(n - 2));\n  \
         const fs = [fib];\n  \
         console.log(fs.map((f) => f(6)));\n}\n",
    );
    assert_eq!(codes_without_env(&p), vec![]);
}

#[test]
fn nested_functions_calling_each_other_without_captures_are_made_with_their_thunks() {
    let p = lower_src(
        "function evenOdd(): (n: number) => boolean {\n  \
         function even(n: number): boolean { return n === 0 ? true : odd(n - 1); }\n  \
         function odd(n: number): boolean { return n === 0 ? false : even(n - 1); }\n  \
         return even;\n}\n\
         function main() {\n  console.log(evenOdd() === evenOdd(), evenOdd()(7));\n}\n",
    );
    assert_eq!(codes_without_env(&p), vec![]);
}
