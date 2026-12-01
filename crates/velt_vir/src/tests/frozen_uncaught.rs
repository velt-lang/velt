//! The uncaught report of a frozen write's error is made once per error type, out of line
//! (`Glue::Uncaught`, frozen_mark.rs `frozen_fault`): each write outside a `catch` that takes it
//! calls that glue, so a program of many frozen writes doesn't repeat the report (#3513).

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
fn a_frozen_write_reports_its_uncaught_error_out_of_line() {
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
    let glue = calls.iter().filter(|s| s.starts_with("_Guncaught")).count();
    assert!(glue >= 1, "`f` calls no uncaught glue: {calls:?}");
    let copies = (v.funcs.iter())
        .filter(|f| f.symbol.starts_with("_Guncaught"))
        .count();
    assert_eq!(copies, 1, "one uncaught glue for `TypeError`");
}
