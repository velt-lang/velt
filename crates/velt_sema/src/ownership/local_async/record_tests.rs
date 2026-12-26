//! What std's functions put in `shared(...)`, which a check by units asks of them.

use super::{any_holds_fn, shares};
use crate::hir::DefId;
use crate::units::codec::defs_tests::{check_by_units, inspect_once};
use crate::units::codec::hook::Hook;

/// A function std shares for the program counts as one the program shares: `ForeignLoop.run<T>`
/// shares a holder of a `T`, which may be a function. `mapped`'s share arrays of numbers.
#[test]
fn a_function_std_shares_for_the_program_counts() {
    let (inspect, found) = inspect_once(|cx| {
        let mut cx = cx.clone();
        let mut holds = |name: &str| -> Option<bool> {
            let mut named = (0..cx.info.len() as u32).map(DefId);
            let d = named.find(|&d| cx.try_fn(d).is_some_and(|f| f.name.ends_with(name)))?;
            let tys = shares(&cx, d)?;
            Some(any_holds_fn(&mut cx, tys))
        };
        (holds("::ForeignLoop.run"), holds("::RegExp.constructor"))
    });
    let hook = Hook {
        inspect: Some(inspect),
        program_facts: false,
    };
    // The import loads `ForeignLoop`, whose `run` std's stage checks though nothing calls it.
    let src = "import { ForeignLoopWake } from \"velt/task\";\n\
               const wake = ForeignLoopWake.none();\nconsole.log(wake.a);\n";
    let (program, diags) = check_by_units(src, hook);
    assert!(program.is_some(), "{diags:?}");
    let (loop_run, regexp) = found.lock().unwrap().take().unwrap();
    assert_eq!(loop_run, Some(true), "a holder of the program's `T`");
    assert_ne!(regexp, Some(true), "what a regular expression compiles to");
}
