//! A call through a parameter of an arrow passed to std, typed there by a function type written in
//! std (`new Promise`'s `resolve` and `reject`), throws what that type says: not what the user's
//! function types of the same shape hold (`throws::std_values`, #3949). A parameter the arrow
//! assigns, or a closure in it does, may hold such a user value: the value's error type comes into
//! the parameter's type with the assignment, so its calls still throw it.

mod common;

use common::programs::{err_src, ok_src};

/// A `(n: number) => void` variable holding a throwing closure, which a `then` callback calls,
/// and executors whose `resolve` has that type; `$BODY` is the executor's body.
const PROGRAM: &str = r#"
class Negative extends Error {}
class Refused extends Error {}

let open: (n: number) => void = (n: number) => {};

function later(n: number): Promise<number> {
  return new Promise((r, reject) => {
    if (n < 0) {
      reject(new Negative("negative"));
      return;
    }
    $BODY
  });
}

async function main(): Promise<void> {
  open = (n: number) => {
    throw new Refused("refused");
  };
  console.log(await later(1));
  try {
    await Promise.resolve().then(() => open(1));
  } catch (e) {
    console.log("caught", e instanceof Refused);
  }
}

main();
"#;

fn program(body: &str) -> String {
    PROGRAM.replace("$BODY", body)
}

#[test]
fn an_executors_resolve_throws_nothing_beside_a_user_value_of_its_type() {
    ok_src(&program("r(n);"));
    // Called in a callback in the executor, and passed on as a value.
    ok_src(&program("queueMicrotask(() => r(n));"));
    ok_src(&program("const k = r;\n    k(n);"));
}

/// [`program`] with a promise that names its error type: the executor may throw nothing else.
fn named(body: &str) -> String {
    program(body)
        .replace("): Promise<number> {", "): Promise<number, Negative> {")
        .replace("new Promise((", "new Promise<number, Negative>((")
}

#[test]
fn an_assigned_executor_parameter_throws_what_its_values_may() {
    // `r` holds `open` when it is called: its call throws `Refused`, which the promise's
    // `Negative` does not allow. The `Refused` comes with `open`'s type, which the assignment
    // brings into `r`'s, not from matching `r`'s type with the user's sites.
    let assigned = "r = open;\n    r(n);";
    let swapped = "const swap = () => {\n      r = open;\n    };\n    swap();\n    r(n);";
    ok_src(&named("r(n);"));
    for body in [assigned, swapped] {
        let e = err_src(&named(body));
        assert!(e.contains("throws `Refused`"), "{e}");
        // Without a written error type the promise rejects with it (#4047).
        ok_src(&program(body));
    }
}
