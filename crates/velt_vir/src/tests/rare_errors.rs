//! The test of a call's result for an error is marked as hardly ever true (`LocalDecl::rare`),
//! so that a back end lays the error's way out of the hot code, also where the call is of a function
//! value and the function passes the error on. There a call may fill in where the error was thrown
//! (std's `fillThrownAt`): not one that calls a function of the program directly.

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

/// How often the function `name` of `src` calls `fillThrownAt` (after a call of std's: veltc's test
/// throw_places, as std's files aren't told apart here).
fn fills(src: &str, name: &str) -> usize {
    let (hir, sm) = super::std_src::check_src_map(src, None);
    let opts = crate::LowerOptions {
        source_map: Some(&sm),
        ..crate::LowerOptions::default()
    };
    let p = crate::lower_with(&hir, &opts);
    let fill = crate::mangle::mangle(velt_common::std_hook!(fill_thrown_at));
    let calls = super::frozen_uncaught::calls(&p, user_fn(&p, name));
    calls.iter().filter(|c| **c == fill).count()
}

#[test]
fn only_a_call_that_may_not_have_recorded_its_errors_place_fills_it_in() {
    let src =
        "function fail(n: number): number { if (n > 1) throw new RangeError(\"no\"); return n; }
         function direct(n: number): number { return fail(n) + fail(n + 1); }
         function value(f: (n: number) => number, n: number): number { return f(n); }
         function main() { console.log(direct(0), value(fail, 0)); }
         main();";
    let found = ["direct", "value"].map(|f| fills(src, f));
    assert_eq!(found, [0, 1], "after direct calls and a function value's");
}
