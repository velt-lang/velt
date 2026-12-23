//! Calls of an overloaded function nested in each other's argument (#5817): each signature is tried,
//! and with an `any` the implementation too, and every try checked the calls inside again, so ten
//! levels took a minute. Which one a call takes is remembered: its argument is checked once for each
//! try, and once more in each try of the calls around it.

use super::common::programs::load_src;
use super::{check_work, serial};

/// `n` calls in each other, around an `any` and around a string.
fn nested(n: usize, arg: &str) -> String {
    format!(
        "function w(t: string): string;\nfunction w(t: number): number;\n\
         function w(t: object): object;\nfunction w(t: any): any {{\n  return t;\n}}\n\
         class C {{\n  m(t: string): string;\n  m(t: number): number;\n  \
         m(t: any): any {{\n    return t;\n  }}\n}}\n\
         function main() {{\n  const s: any = \"q\";\n  const c = new C();\n  \
         console.log({}{arg}{});\n}}\n",
        "w(c.m(".repeat(n),
        "))".repeat(n)
    )
}

#[test]
fn nested_overloaded_calls_do_not_multiply_the_work() {
    let _serial = serial();
    for arg in ["s", "\"q\""] {
        let checks = [1, 2, 4, 8].map(|n| {
            let loaded = load_src(&nested(n, arg));
            let start = check_work().expr_checks;
            let (_, diags) = loaded.check();
            let work = check_work().expr_checks - start;
            assert!(diags.iter().all(|d| !d.is_error()), "{diags:?}");
            work
        });
        // Twice the depth is at most four times the work: before, 16 times from 1 to 2 already.
        let grows = checks.windows(2).all(|w| w[1] <= 4 * w[0]);
        assert!(grows, "expressions checked around {arg}: {checks:?}");
    }
}
