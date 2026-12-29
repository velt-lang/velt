//! An error lowering finds to leave a function that lower/can_throw/ said throws nothing: the
//! function and its callers are lowered again as ones that throw (passes.rs), so that the program
//! is the one it would have been.

use super::*;
use crate::lower::{ignoring_errors_of, lost_misses};

pub(super) const PROGRAM: &str = "class Box { constructor(public n: number) {} get twice(): number { return over(this.n) * 2; } }\n\
    function over(n: number): number { if (n > 3) { throw new Error(\"big\"); } return n; }\n\
    function next(n: number): number { return over(n) + 1; }\n\
    const each = (f: (n: number) => number, n: number): number => f(n);\n\
    async function later(n: number): Promise<number> { return next(n); }\n\
    function* steps(n: number): Generator<number> { yield n; yield over(n); }\n\
    async function main(): Promise<void> {\n\
      for (const n of [1, 5]) {\n\
        try { console.log(next(n), each(next, n), new Box(n).twice, await later(n)); }\n\
        catch (e) { console.log((e as Error).message); }\n\
        try { for (const x of steps(n)) { console.log(x); } }\n\
        catch (e) { console.log((e as Error).message); }\n\
      }\n\
    }\n";

#[test]
fn a_missed_error_gives_the_program_it_would_have_been() {
    let right = lower_src(PROGRAM).to_string();
    for (name, missed) in [("over", 1), ("next", 0), ("later", 0), ("steps", 1)] {
        let (v, passes) = ignoring_errors_of(name, || lower_src(PROGRAM));
        assert!(passes >= missed, "nothing missed the errors of {name}");
        assert!(
            v.to_string() == right,
            "another program without {name}'s errors"
        );
    }
}

/// One of std too, whatever velt_sema says of what it throws.
#[test]
fn a_missed_error_of_std_is_no_maybe_in_the_next_pass() {
    let lost = lost_misses(&std_src::check_src("console.log(1);"));
    assert!(lost.is_empty(), "{lost:?}");
}
