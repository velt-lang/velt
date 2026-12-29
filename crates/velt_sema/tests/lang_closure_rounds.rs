//! A program that calls a function value is checked once. Such a call may throw, by the one error type
//! of every function, and what reports an error is live only where some code makes one: taking the
//! type for an error that is thrown had every program with a closure checked a second time, for the
//! code that prints it (`lazy_std::too_late`). The process-wide round counter
//! (`velt_sema::check_rounds`) counts the rounds of one program: this file has one test.

mod common;

use common::programs::ok_src;

#[test]
fn a_program_that_calls_a_function_value_is_checked_once() {
    for src in [
        "const say = (s: string): void => console.log(s);\nsay(\"hello\");",
        "function apply<T>(x: T, f: (x: T) => T): T { return f(x); }\nconsole.log(apply(\"a\", (s) => s));",
        "async function one(): Promise<number> { return 1; }\nasync function main() { console.log(await one()); }\nmain();",
        "function f(g: () => number): number { try { return g(); } catch (e) { return e.message.length; } }\nconsole.log(f(() => { throw new RangeError(\"no\"); }));",
    ] {
        let before = velt_sema::check_rounds();
        ok_src(src);
        assert_eq!(velt_sema::check_rounds() - before, 1, "{src}");
    }
}
