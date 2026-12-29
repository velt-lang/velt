//! A frozen write throws its `TypeError` out of the function (frozen_mark.rs `frozen_fault`): the
//! function has no report of an uncaught error, inline or as a call, so a program of many frozen
//! writes doesn't repeat it (#3513).

use super::*;
use crate::vir::{Callee, Terminator};

/// An uncaught report owns the error. A local holding
/// the pointer solely to lend its address costs one stack slot per exit.
#[test]
fn uncaught_pointer_errors_need_no_slot_at_the_call() {
    use crate::vir::{Operand, Rvalue, Stmt, Ty};

    let v = lower_ok(&std_src::check_std_src(
        "uncaught_pointer",
        r#"import { uncaught } from "velt/lang/intrinsics";
           function main() { uncaught(new Error("lost")); }"#,
    ));
    let mut reports = 0;
    for f in v.funcs.iter().filter(|f| f.symbol == "_V4main") {
        for b in &f.blocks {
            let Terminator::Call {
                callee: Callee::Func(id),
                args,
                ..
            } = &b.term
            else {
                continue;
            };
            if !v.funcs[id.0 as usize].symbol.starts_with("_Guncaught") {
                continue;
            }
            reports += 1;
            let [Operand::Copy(arg)] = args.as_slice() else {
                continue;
            };
            for stmt in &b.stmts {
                let Stmt::Assign(dst, Rvalue::AddrOf(p)) = stmt else {
                    continue;
                };
                if dst == arg && p.proj.is_empty() {
                    assert_ne!(f.locals[p.local.0 as usize].ty, Ty::Ptr, "{}", f.symbol);
                }
            }
        }
    }
    assert!(reports > 0, "no uncaught report was reached");
}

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

/// What prints any value is only in a program that throws one that is no `Error`: the report of a
/// cast's error had it in every program with a cast (#7832).
#[test]
fn an_error_brings_no_printer_of_other_values() {
    const CAST: &str = "class A { n: number = 1; }
interface Held { n: number }
const loose: any = new A();
const held = loose as Held;
THROWS
console.log(held.n);
";
    for (throws, prints) in [
        ("", false),
        ("if (held.n > 1) { throw new RangeError(\"far\"); }", false),
        (
            "class Own extends Error { at = [1]; } if (held.n > 1) { throw new Own(\"far\"); }",
            false,
        ),
        ("if (held.n > 1) { throw loose; }", true),
    ] {
        let v = lower_src(&CAST.replace("THROWS", throws));
        let printer = v.funcs.iter().any(|f| f.symbol.contains("inspect__layout"));
        assert_eq!(printer, prints, "{throws}");
    }
}
