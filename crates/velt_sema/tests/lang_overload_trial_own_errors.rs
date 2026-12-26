//! The try of an overload's signature that checks another function's body on demand: that body's
//! errors are its own, reported once by its own check, and the signature isn't refused for them
//! ("no overload of `pick` matches this call: overload 1 of 2: mismatched types", about a line of
//! another function).

mod common;

use common::programs::{err_src, ok_src};

const PICKS: &str = r#"
function pick(a: number, b: number): number;
function pick(a: string): string;
function pick(a: number | string, b?: number): number | string {
  return typeof a === "string" ? a : a + (b ?? 0);
}
class Picker {
  pick(a: number, b: number): number;
  pick(a: string): string;
  pick(a: number | string, b?: number): number | string {
    return pick(a as number, b ?? 0);
  }
  static of(a: number, b: number): number;
  static of(a: string): string;
  static of(a: number | string, b?: number): number | string {
    return pick(a as number, b ?? 0);
  }
}
"#;

/// The program that prints `call`, whose argument calls `later`, checked for its result; `n` is
/// what `later` gives a `number`.
fn calling(call: &str, n: &str) -> String {
    format!(
        "{PICKS}
function main(): void {{
  console.log({call});
}}
function later() {{
  const n: number = {n};
  console.log(n);
  return 1;
}}
main();
"
    )
}

const CALLS: [&str; 3] = [
    "pick(1, later())",
    "new Picker().pick(1, later())",
    "Picker.of(1, later())",
];

#[test]
fn an_error_of_a_body_checked_in_the_try_is_that_bodys_alone() {
    for call in CALLS {
        let e = err_src(&calling(call, "\"x\""));
        assert_eq!(e.matches("error:").count(), 1, "{call}: {e}");
        assert!(e.contains("expected f64, found string"), "{call}: {e}");
        assert!(!e.contains("no overload"), "{call}: {e}");
    }
}

#[test]
fn an_error_of_the_call_itself_still_refuses_it() {
    for call in CALLS {
        ok_src(&calling(call, "1"));
        let e = err_src(&calling(&call.replace("later()", "\"x\""), "1"));
        assert!(e.contains("no overload of"), "{call}: {e}");
    }
}
