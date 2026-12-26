//! The test of a call's result for an error is marked as hardly ever true (`LocalDecl::rare`),
//! so that a back end lays the error's way out of the hot code, also where the call is of a function
//! value and the function passes the error on.

use super::{lower_src, user_fn};
use crate::vir::{Operand, Program, Terminator};

/// How many branches of the function `name` are on a test marked as rare, and on others.
fn branches(p: &Program, name: &str) -> (usize, usize) {
    let f = user_fn(p, name);
    let rare = |t: &Operand| matches!(t, Operand::Copy(p) if f.locals[p.local.0 as usize].rare);
    let tests = f.blocks.iter().filter_map(|b| match &b.term {
        Terminator::Branch { cond, .. } => Some(rare(cond)),
        _ => None,
    });
    let (yes, no): (Vec<bool>, Vec<bool>) = tests.partition(|&r| r);
    (yes.len(), no.len())
}

#[test]
fn a_test_for_a_calls_error_is_rare_and_a_condition_is_not() {
    let p = lower_src(
        "function fail(n: number): number { if (n > 1) throw new RangeError(\"no\"); return n; }
         function twice(f: (n: number) => number, n: number): number { return f(n) + f(n); }
         function plain(n: number): number { if (n > 1) { return 2; } return 1; }
         function main() { console.log(twice(fail, 1), twice((n) => n + 1, 2), plain(3)); }
         main();",
    );
    assert_eq!(branches(&p, "twice").0, 2, "one for each call");
    assert_eq!(branches(&p, "plain"), (0, 1));
}
