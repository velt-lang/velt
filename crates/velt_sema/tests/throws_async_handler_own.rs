//! An `async` closure that calls a function through `any` and throws an error of its own which
//! the written errors of its promise leave out is a compile error, as one that calls nothing
//! through `any` (`throws::own_errors`, #5671): both errors are one `any` once such calls throw.
//! Each closure is checked in a program of its own: another error in it would report all of them.

mod common;

use common::programs::{err_src, ok_src};

/// Two handlers stored as the same function type, the second with the body `$BODY`.
const PROGRAM: &str = r#"
class MyErr extends Error {
  code = 7;
}
const guard = (k: string): void => {
  if (k === "bad") {
    throw new TypeError(k);
  }
};
const hook: any = guard;
let count = 0;
function note(k: string): void {
  hook(k);
}
function own(): void {
  note("ok");
  if (count === 0) {
    throw new RangeError("own");
  }
}
async function rejects(): Promise<void> {
  own();
}
function go(f: () => Promise<number, $E> | number): unknown {
  return f();
}
go(() => {
  note("ok");
  return 1;
});
go(async () => {
  $BODY
  return 1;
});
"#;

fn program(error: &str, body: &str) -> String {
    PROGRAM.replace("$E", error).replace("$BODY", body)
}

#[test]
fn an_own_error_the_promise_leaves_out_is_reported() {
    let thrown = "if (count === 0) { throw new RangeError(\"mine\"); }";
    let caught = "try { note(\"ok\"); own(); } catch (e) { throw e; }";
    for (error, body) in [
        ("MyErr", format!("note(\"ok\"); {thrown}")),
        ("MyErr", format!("{thrown} note(\"ok\");")),
        ("MyErr", "own();".to_string()),
        ("MyErr", "await rejects();".to_string()),
        ("MyErr", caught.to_string()),
        ("never", format!("note(\"ok\"); {thrown}")),
        ("never", "own();".to_string()),
    ] {
        let e = err_src(&program(error, &body));
        assert!(
            e.contains("this function throws `RangeError`"),
            "{body}: {e}"
        );
    }
}

/// Promises kept in a field, each made by an `async` function that awaits the one before: what
/// one rejects with is in its field's type a check later.
const FIELDS: &str = r#"
class First {
  p: Promise<number> | undefined;
  constructor() {
    this.p = load(-1);
  }
}
const first = new First();
async function middle(): Promise<number> {
  const p = first.p;
  note("ok");
  return p === undefined ? 0 : await p;
}
class Second {
  p: Promise<number> | undefined;
  constructor() {
    this.p = middle();
  }
}
const second = new Second();
async function load(x: number): Promise<number> {
  if (x < 0) {
    throw new RangeError("late");
  }
  return x;
}
"#;

#[test]
fn one_a_later_check_finds_is_reported() {
    for field in ["first", "second"] {
        for error in ["MyErr", "never"] {
            let body = format!("note(\"ok\"); const p = {field}.p; if (p) {{ await p; }}");
            let e = err_src(&format!("{FIELDS}{}", program(error, &body)));
            assert!(
                e.contains("this function throws `RangeError`"),
                "{field}: {e}"
            );
        }
    }
}

#[test]
fn what_a_call_through_any_throws_is_not() {
    for error in ["MyErr", "never"] {
        ok_src(&program(error, "note(\"ok\");"));
    }
    ok_src(&program(
        "MyErr",
        "note(\"ok\"); if (count === 0) { throw new MyErr(\"w\"); }",
    ));
}
