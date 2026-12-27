//! A `try` without a `catch` throws what its body does: a call of a function value there is asked
//! by the value's type, like one outside a `try`, and doesn't count as an operation that throws
//! whatever is called.

use super::*;

const SRC: &str = "let done = 0;
function end(): void { done += 1; }
function kept<R>(f: () => R): R { try { return f(); } finally { end(); } }
function nested<R>(f: () => R): R { try { return kept(f); } finally { try { end(); } finally { end(); } } }
function made(n: number): string { if (n > 3) { throw new Error(\"big\"); } return \"s\"; }
function calm(): number { return nested(() => 1); }
function wild(n: number): string { return nested(() => made(n)); }
try { console.log(calm(), wild(5)); } catch { console.log(\"caught\", done); }
";

#[test]
fn a_finally_throws_only_what_the_function_it_calls_may() {
    let v = lower_src(SRC);
    let ret = |name: &str| {
        let symbol = format!("_V4mainN{}{name}", name.len());
        let short = format!("_V{}{name}", name.len());
        let f = (v.funcs.iter()).find(|f| f.symbol == symbol || f.symbol == short);
        f.unwrap_or_else(|| panic!("no `{name}`:\n{v}")).ret
    };
    assert!(ret("calm") == vir::Ty::F64, "{v}");
    assert!(ret("wild") != ret("calm"), "{v}");
}
