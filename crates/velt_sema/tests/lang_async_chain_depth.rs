//! Long chains of async functions awaiting each other (#3974): the type of each call's promise
//! carries what the callee throws, which checks the callee's body inside the caller's. Past the
//! stack budget the callee is checked later and the error types come from the check after,
//! instead of the checking thread overflowing its stack. What a function throws is then
//! resolved through the callees' sources, already checked, with a stack of frames rather than
//! one nested call per function in the chain.

mod common;

use common::programs::{err_src, ok_src};

/// `f0` awaits `f1`, ..., `f{n-1}` awaits `f{n}`; `f{n}` throws a `RangeError` when `throws`.
fn chain(n: usize, throws: bool) -> String {
    let mut out = String::new();
    for i in 0..n {
        let next = i + 1;
        out.push_str(&format!(
            "async function f{i}(): Promise<number> {{ return (await f{next}()) + 1; }}\n"
        ));
    }
    let last = match throws {
        true => "if (Math.random() < 2) { throw new RangeError(\"deep\"); } return 0;",
        false => "return 0;",
    };
    out.push_str(&format!(
        "async function f{n}(): Promise<number> {{ {last} }}\n"
    ));
    out
}

#[test]
fn ten_thousand_chained_async_functions_check() {
    let src = chain(10_000, false);
    ok_src(&format!(
        "{src}async function main(): Promise<void> {{ console.log(await f0()); }}"
    ));
}

#[test]
fn fifty_thousand_chained_async_functions_check() {
    let src = chain(50_000, false);
    ok_src(&format!(
        "{src}async function main(): Promise<void> {{ console.log(await f0()); }}"
    ));
}

/// `f0` calls `f1`, ..., `f{n-1}` calls `f{n}`, which throws a `RangeError`; none is async.
fn sync_chain(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        let next = i + 1;
        out.push_str(&format!(
            "function f{i}(): number {{ return f{next}() + 1; }}\n"
        ));
    }
    out.push_str(&format!(
        "function f{n}(): number {{ if (Math.random() < 2) {{ throw new RangeError(\"deep\"); }} return 0; }}\n"
    ));
    out
}

#[test]
fn a_150_000_deep_sync_chain_carries_the_bottom_error_to_the_top() {
    // Without async there is no body check inside another: 50,000 functions fit in the stack
    // with the recursive walk, 150,000 did not.
    let src = sync_chain(150_000);
    let r = err_src(&format!(
        "{src}function top(): number throws TypeError {{ return f0(); }}
         function main() {{}}"
    ));
    assert!(
        r.contains("`top` throws `RangeError`, which its `throws` clause does not allow"),
        "{r}"
    );
    // A `catch` around it, and a function value of `f0`, see the `RangeError` (both resolve
    // what `f0` throws through the whole chain while `main` is checked).
    ok_src(&format!(
        "{src}function main() {{
           try {{ console.log(f0()); }} catch (e) {{ console.log(e.message); }}
           const g: () => number throws RangeError = f0;
           console.log(typeof g);
         }}"
    ));
}

#[test]
fn a_deep_chain_carries_the_bottom_error_to_the_top() {
    // Deep enough to pass the stack budget: the error thrown at the bottom still reaches the
    // top, where a `throws` clause without it is reported.
    let src = chain(3_000, true);
    let r = err_src(&format!(
        "{src}async function top(): Promise<number> throws TypeError {{ return await f0(); }}
         function main() {{}}"
    ));
    assert!(
        r.contains("`top` throws `RangeError`, which its `throws` clause does not allow"),
        "{r}"
    );
    // And a `catch` around it sees a `RangeError`.
    ok_src(&format!(
        "{src}async function main(): Promise<void> {{
           try {{ console.log(await f0()); }} catch (e) {{ console.log(e.message); }}
         }}"
    ));
}

#[test]
fn a_ten_thousand_deep_throwing_chain_checks_in_linear_time() {
    // Every promise above the stack budget is checked against the final inference, and each
    // check that differs keeps the hints of the functions below it for the next check: walked
    // once between all the checks, not once per check (about 650 s at this depth when each
    // check walked the chain below it with a list of the functions seen, a few seconds now).
    // The bound is far above the time taken, also on a busy machine, and far below the
    // walk per check.
    let src = chain(10_000, true);
    let start = std::time::Instant::now();
    let r = err_src(&format!(
        "{src}async function top(): Promise<number> throws TypeError {{ return await f0(); }}
         function main() {{}}"
    ));
    let took = start.elapsed();
    assert!(
        r.contains("`top` throws `RangeError`, which its `throws` clause does not allow"),
        "{r}"
    );
    assert!(took < std::time::Duration::from_secs(90), "took {took:?}");
}

#[test]
fn a_deep_chain_of_catches_checks() {
    let mut src = String::new();
    let n = 3_000;
    for i in 0..n {
        let next = i + 1;
        src.push_str(&format!(
            "async function f{i}(): Promise<number> {{ try {{ return await f{next}(); }} catch (e) {{ throw e; }} }}\n"
        ));
    }
    src.push_str(&format!(
        "async function f{n}(): Promise<number> {{ throw new TypeError(\"bottom\"); }}\n"
    ));
    let r = err_src(&format!(
        "{src}async function top(): Promise<number> throws RangeError {{ return await f0(); }}
         function main() {{}}"
    ));
    assert!(r.contains("`top` throws `TypeError`"), "{r}");
}
