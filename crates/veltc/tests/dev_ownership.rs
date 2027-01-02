//! A save after which a function keeps its argument, or no longer, goes on: also for a caller that waits with the
//! argument in hand. Without the kept lowering, and where the functions are others, it restarts.
mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};
use std::io::Write;

const MAIN: &str = r#"import { readLineSync } from "velt/process";
import { f, Box, previous } from "./lib";
function call(): void {
  const b = new Box();
  console.log("entered");
  readLineSync();
  const before = previous();
  const value = f(b);
  b.n = 13;
  console.log("answer", before, value, previous());
}
setInterval(() => { call(); }, 50);
"#;

const LIB: &str = r#"export class Box { n = 7; }
let kept: Box | null = null;
export function previous(): number {
  const v = kept;
  return v === null ? -1 : v.n;
}
export function f(x: Box): number { return x.n; }
"#;

fn save(keep: bool) {
    let dir = test_dir::TestDir::new();
    let lib = |store| {
        let text = if store {
            LIB.replace("return x.n;", "kept = x; return x.n;")
        } else {
            LIB.to_string()
        };
        std::fs::write(dir.path().join("lib.velt"), text).unwrap();
    };
    std::fs::write(dir.path().join("main.velt"), MAIN).unwrap();
    lib(!keep);
    let (dev, mut input) = Dev::waiting(
        dir.path(),
        &[("VELT_DEBUG_ALLOC", "1"), ("VELT_RC_STATS", "1")],
    );
    dev.wait_stdout(Mark::default(), "entered").unwrap();
    let mark = dev.mark();
    lib(keep);
    dev.wait_stderr_any(
        mark,
        &[
            "velt dev: restarted",
            "velt dev: hot-swapped",
            "velt dev: build failed",
        ],
    )
    .unwrap();
    let log = dev.stderr_since(mark).join("\n");
    assert!(log.contains("velt dev: hot-swapped"), "{log}");
    writeln!(input, "continue").unwrap();
    let expected = if keep {
        "answer -1 7 13"
    } else {
        "answer -1 7 -1"
    };
    assert_eq!(dev.stdout_line(mark, "answer ").unwrap(), expected);
    let log = dev.stderr_since(Mark::default()).join("\n");
    assert!(!log.contains("velt debug-alloc:"), "{log}");
}

#[test]
fn the_function_now_keeps_its_argument() {
    save(true);
}

#[test]
fn the_function_no_longer_keeps_its_argument() {
    save(false);
}

#[test]
fn a_waiting_caller_still_needs_the_contract_of_a_removed_function() {
    let dir = test_dir::TestDir::new();
    let lib = dir.path().join("lib.velt");
    let src = format!(
        r#"import {{ readLineSync }} from "velt/process";
{LIB}
export function call(): void {{
  const b = new Box();
  console.log("entered");
  readLineSync();
  console.log(previous(), f(b));
}}
"#
    );
    std::fs::write(&lib, &src).unwrap();
    std::fs::write(
        dir.path().join("main.velt"),
        "import { call } from \"./lib\";\nsetInterval(() => { call(); }, 50);\n",
    )
    .unwrap();
    let (dev, _input) = Dev::waiting(dir.path(), &[("VELT_DEV_WARM", "off")]);
    dev.wait_stdout(Mark::default(), "entered").unwrap();
    let mark = dev.mark();
    std::fs::write(
        &lib,
        src.replace("function f(", "function g(")
            .replace("f(b)", "g(b)"),
    )
    .unwrap();
    dev.wait_stderr(mark, "velt dev: hot-swapped").unwrap();
    let mark = dev.mark();
    std::fs::write(&lib, src.replace("return x.n;", "kept = x; return x.n;")).unwrap();
    dev.wait_stderr_any(
        mark,
        &[
            "velt dev: restarted",
            "velt dev: hot-swapped",
            "velt dev: build failed",
        ],
    )
    .unwrap();
    let log = dev.stderr_since(mark).join("\n");
    assert!(
        log.contains("velt dev: restarted (the signature of "),
        "{log}"
    );
}

#[test]
fn a_closure_in_the_edited_file_keeps_the_other_argument() {
    let dir = test_dir::TestDir::new();
    let lib = dir.path().join("lib.velt");
    let before = LIB.replace(
        "export function f(x: Box): number { return x.n; }",
        r#"export function run(): number {
  const f = (x: Box, y: Box): number => { kept = y; return x.n + y.n - 7; };
  const b = new Box();
  const other = new Box();
  const n = f(b, other);
  other.n = 11;
  b.n = 13;
  return n;
}"#,
    );
    std::fs::write(&lib, &before).unwrap();
    std::fs::write(
        dir.path().join("main.velt"),
        r#"import { run, previous } from "./lib";
setInterval(() => { console.log("result", run(), previous()); }, 50);
"#,
    )
    .unwrap();
    let dev = Dev::start_with_env(
        dir.path(),
        &["--timings"],
        &[
            ("VELT_DEV_WARM", "1"),
            ("VELT_DEBUG_ALLOC", "1"),
            ("VELT_RC_STATS", "1"),
        ],
    );
    dev.wait_stdout(Mark::default(), "result 7 11").unwrap();
    let mark = dev.mark();
    // Both versions write the same slot. A change to which slots are
    // assigned would make the compiler lower the whole program again.
    std::fs::write(lib, before.replace("kept = y;", "kept = x;")).unwrap();
    dev.wait_stderr_any(
        mark,
        &[
            "velt dev: restarted",
            "velt dev: hot-swapped",
            "velt dev: build failed",
        ],
    )
    .unwrap();
    // Closure parameters have fixed modes. Storing a different one can swap.
    let log = dev.stderr_since(mark).join("\n");
    assert!(!log.contains("velt dev: build failed"), "{log}");
    dev.wait_stdout(mark, "result 7 13").unwrap();
    let log = dev.stderr_since(Mark::default()).join("\n");
    assert!(!log.contains("velt debug-alloc:"), "{log}");
}

/// The old call waits throughout both saves. A name missing from the
/// middle version must still be compared with the version that called it.
fn returns_after_gap(before: &str, middle: &str, restored: &str, reason: &str, warm: &str) {
    let dir = test_dir::TestDir::new();
    let lib = dir.path().join("lib.velt");
    let write = |body: &str| {
        std::fs::write(
            &lib,
            format!(
                r#"import {{ readLineSync }} from "velt/process";
{body}
"#
            ),
        )
        .unwrap();
    };
    write(before);
    std::fs::write(
        dir.path().join("main.velt"),
        "import { call } from \"./lib\";\nsetInterval(() => { call(); }, 50);\n",
    )
    .unwrap();
    let (dev, _input) = Dev::waiting(dir.path(), &[("VELT_DEV_WARM", warm)]);
    dev.wait_stdout(Mark::default(), "entered").unwrap();
    for (body, expected) in [(middle, "velt dev: hot-swapped"), (restored, reason)] {
        let mark = dev.mark();
        write(body);
        dev.wait_stderr_any(
            mark,
            &[
                "velt dev: restarted",
                "velt dev: hot-swapped",
                "velt dev: build failed",
            ],
        )
        .unwrap();
        let log = dev.stderr_since(mark).join("\n");
        assert!(log.contains(expected), "{log}");
    }
}

#[test]
fn a_class_returns_with_another_field() {
    let before = r#"class Box { n = 7; }
function f(x: Box): number { return x.n; }
export function call(): void {
  const b = new Box();
  console.log("entered");
  readLineSync();
  console.log(f(b));
}"#;
    let middle = before
        .replace("Box", "Other")
        .replace("function f(", "function g(")
        .replace("f(b)", "g(b)");
    for warm in ["off", "1"] {
        returns_after_gap(
            before,
            &middle,
            &before.replace("n = 7;", "m = 4; n = 7;"),
            "velt dev: restarted",
            warm,
        );
    }
}

#[test]
fn a_function_returns_with_another_parameter_type() {
    let before = r#"export class Box { n = 7; }
function f(x: Box): number { return x.n; }
export function call(): void {
  const b = new Box();
  console.log("entered");
  readLineSync();
  console.log("answer", f(b));
}"#;
    let middle = before
        .replace("function f(", "function g(")
        .replace("f(b)", "g(b)");
    let after = before
        .replace("x: Box", "x: string")
        .replace("return x.n;", "return x.length;")
        .replace("f(b)", "f(\"hello\")");
    for warm in ["off", "1"] {
        returns_after_gap(
            before,
            &middle,
            &after,
            "velt dev: restarted (the signature of ",
            warm,
        );
    }
}
