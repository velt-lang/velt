//! Long chains of async functions awaiting each other (#3974): the type of each call's promise
//! carries what the callee throws, which checks the callee's body inside the caller's. Past the
//! stack budget the callee is checked later and the error types come from the check after,
//! instead of the checking thread overflowing its stack.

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
