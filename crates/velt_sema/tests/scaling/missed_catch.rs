//! The warning for a `catch` that misses errors of calls through `any` (#5629) looks for the
//! first `catch` that a call of the function in the way is behind. It walked the calls again for
//! every `catch`: 300 of them in 4,000 functions took as long as the rest of the check. It looks
//! twice, in the check given up and in the last one.

use super::common::programs::load_src;
use super::{check_work, serial};

/// `fns` functions that call each other, and `tries` `catch` clauses around calls of them. Only
/// the last one leads to `via`, whose `throws` can't take an `any`.
fn program(fns: usize, tries: usize) -> String {
    let mut out = String::from(
        "interface Failure {\n  code(): number;\n}\nclass Bad implements Failure {\n  code(): number {\n    return 1;\n  }\n}\nfunction boom(x: number): number {\n  if (x < 0) throw new RangeError(\"neg\");\n  return x;\n}\n\
         const f: any = boom;\nfunction via(x: number): number throws Failure {\n  if (x > 9) {\n    const b: Failure = new Bad();\n    throw b;\n  }\n  return f(x) as number;\n}\n\
         function f0(x: number): number {\n  return x;\n}\nfunction f1(x: number): number {\n  return f0(x);\n}\n",
    );
    for i in 2..fns {
        let (a, b, c) = (i - 1, i - 2, i / 2);
        out += &format!(
            "function f{i}(x: number): number {{\n  return x > 0 ? f{a}(x) : x < 0 ? f{b}(x) : f{c}(x);\n}}\n"
        );
    }
    out += "function main(): void {\n";
    for t in 0..tries {
        let call = match t + 1 == tries {
            true => "via(1)".to_string(),
            false => format!("f{}(1)", fns - 1 - t % (fns / 2)),
        };
        out +=
            &format!("  try {{\n    {call};\n  }} catch (e) {{\n    console.log(\"c\");\n  }}\n");
    }
    out + "}\nmain();\n"
}

/// `n` implementations of an interface, `n` overrides and `n` callbacks, each called in a `try` of
/// its own through the interface, the base class and the parameter. Only the last one leads to
/// `via`.
fn indirect(n: usize) -> String {
    let mut out = program(2, 0).replace("function main(): void {\n}\nmain();\n", "");
    out += "interface Go {\n  go(x: number): number;\n}\nclass Base {\n  run(x: number): number {\n    return x;\n  }\n}\n\
            function apply(g: (x: number) => number): number {\n  return g(1);\n}\n";
    let mut tries = String::new();
    for i in 0..n {
        out += &format!(
            "class A{i} implements Go {{\n  go(x: number): number {{\n    return x + {i};\n  }}\n}}\n\
             class B{i} extends Base {{\n  override run(x: number): number {{\n    return x + {i};\n  }}\n}}\n"
        );
        for call in [
            "a.go(1)".to_string(),
            "b.run(1)".to_string(),
            format!("apply((x) => x + {i})"),
        ] {
            tries += &format!(
                "  try {{\n    {call};\n  }} catch (e) {{\n    console.log(\"c\");\n  }}\n"
            );
        }
    }
    out + "function calls(a: Go, b: Base): void {\n"
        + &tries
        + "  try {\n    via(1);\n  } catch (e) {\n    console.log(\"c\");\n  }\n}\ncalls(new A0(), new B0());\n"
}

fn warnings_and_steps(src: &str) -> (usize, u64) {
    let before = check_work().missed_catch_steps;
    let (_, diags) = load_src(src).check();
    let warned = (diags.iter())
        .filter(|d| {
            d.message
                .contains("misses what a function called through `any`")
        })
        .count();
    (warned, check_work().missed_catch_steps - before)
}

#[test]
fn a_missed_catch_is_looked_for_once() {
    let _serial = serial();
    for (fns, tries) in [(50, 4), (50, 40), (200, 40)] {
        let (warned, steps) = warnings_and_steps(&program(fns, tries));
        assert_eq!(warned, 1, "{fns} functions, {tries} `catch` clauses");
        // Each function's calls once.
        assert!(
            (1..=2 * (3 * fns + tries + 10) as u64).contains(&steps),
            "{fns} functions, {tries} `catch` clauses: {steps} functions looked at"
        );
    }
}

#[test]
fn what_a_call_may_run_is_looked_at_once() {
    let _serial = serial();
    for n in [10, 40] {
        let (warned, steps) = warnings_and_steps(&indirect(n));
        assert_eq!(warned, 1, "{n} of each");
        assert!(
            (3 * n as u64..=2 * (10 * n + 20) as u64).contains(&steps),
            "{n} of each: {steps} functions looked at"
        );
    }
}

/// Closures whose `throws` takes `Error` let every such error reach the `catch`: no warning.
#[test]
fn a_catch_that_misses_no_error_is_not_named() {
    let _serial = serial();
    let src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/lang/any_call_error_clause_closures.velt"
    ));
    assert_eq!(warnings_and_steps(src).0, 0);
    let narrow = src.replace("number throws Error => ", "number throws RangeError => ");
    assert_eq!(warnings_and_steps(&narrow).0, 1);
}
