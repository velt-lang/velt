//! A frozen write throws its `TypeError` out of the function (frozen_mark.rs `frozen_fault`): the
//! function has no report of an uncaught error, inline or as a call, so a program of many frozen
//! writes doesn't repeat it (#3513).

use super::*;
use crate::vir::{Callee, Terminator};

/// The symbols `f` of `src` calls: functions and externs.
pub(super) fn calls(v: &vir::Program, f: &vir::Function) -> Vec<String> {
    (f.blocks.iter())
        .filter_map(|b| match &b.term {
            Terminator::Call {
                callee: Callee::Func(id),
                ..
            } => Some(v.funcs[id.0 as usize].symbol.clone()),
            Terminator::Call {
                callee: Callee::Extern(id),
                ..
            } => Some(v.externs[id.0 as usize].symbol.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_frozen_write_throws_and_reports_nothing_itself() {
    let v = lower_src(
        "const t: number[] = [1];\nObject.freeze(t);\n\
         function f(xs: number[], k: number): number {\n  xs[0] = k;\n  xs.push(k);\n  \
         xs.length = 1;\n  return xs[0];\n}\nconsole.log(f([0], 1));\n",
    );
    let calls = calls(&v, user_fn(&v, "f"));
    assert!(
        calls.iter().any(|s| s.contains("frozenArray")),
        "no frozen test in `f`: {calls:?}\n{v}"
    );
    assert!(
        !calls.iter().any(|s| s.contains("uncaughtReport")),
        "`f` reports the error inline: {calls:?}"
    );
    assert!(
        !calls.iter().any(|s| s.starts_with("_Guncaught")),
        "`f` ends the program for an error it can throw: {calls:?}"
    );
}
