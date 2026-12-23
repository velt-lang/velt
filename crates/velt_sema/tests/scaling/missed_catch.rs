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

#[test]
fn a_missed_catch_is_looked_for_once() {
    let _serial = serial();
    for (fns, tries) in [(50, 4), (50, 40), (200, 40)] {
        let src = program(fns, tries);
        let before = check_work().missed_catch_steps;
        let (_, diags) = load_src(&src).check();
        let warned = (diags.iter())
            .filter(|d| {
                d.message
                    .contains("misses what a function called through `any`")
            })
            .count();
        let steps = check_work().missed_catch_steps - before;
        assert_eq!(warned, 1, "{fns} functions, {tries} `catch` clauses");
        assert!(
            (1..=2 * (fns as u64 + 5)).contains(&steps),
            "{fns} functions, {tries} `catch` clauses: {steps} functions looked at"
        );
    }
}
