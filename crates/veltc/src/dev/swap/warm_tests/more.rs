//! A function more at the end of a file.

use super::differential::{Differential, Reload};

const SRC: &str = r#"import { join } from "velt/path";
const SIZES: number[] = [1, 2, 3];
let seen = 0;
function at(i: number): number {
  if (i > 9) { throw new RangeError(`no ${i}`); }
  return SIZES[i];
}
function main() {
  const two = at(1);
  seen += two;
  console.log(two, `${two}!`, join("a", "b"));
}
"#;

#[test]
fn a_function_more_at_the_end_is_warm() {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    d.roomless = std::env::var_os("ROOMLESS").is_some();
    let alone = format!("{SRC}\nfunction shown(n: number): string {{\n  return `<${{n}}>`;\n}}\n");
    let used = alone.replace("log(two,", "log(two, shown(two),");
    let body = used.replace(
        "return `<",
        "if (n > 8) { throw new Error(\"big\"); }\n  return `<",
    );
    let text = body.replace("`<", "`[");
    let typed = text.replace("shown(n: number)", "shown(n: number, _by = 1)");
    let two = format!("{alone}export function second() {{ console.log(shown(7)); }}\n");
    let gone = SRC.to_string();
    // Another interface than in the save before is every caller's: lowered whole.
    for (what, edit, whole) in [
        ("alone", &alone, false),
        ("used", &used, false),
        ("body", &body, true),
        ("text", &text, false),
        ("typed", &typed, true),
        ("alone again", &alone, true),
        ("named", &alone.replace("shown", "told"), false),
        ("two", &two, false),
        ("gone", &gone, false),
    ] {
        let out = d.reload(&[("main.velt", edit)]);
        assert!(matches!(out, Reload::Warm), "{what}: {out:?}");
        assert_eq!(d.whole.is_some(), whole, "{what}: {:?}", d.whole);
    }
}

/// Functions of every kind after the last one, used by an edited one, in a program that has the std code they
/// use.
#[test]
fn functions_of_each_kind_are_warm() {
    let kinds = [
        ("function first<T>(xs: T[]): T { return xs[0]; }", "first([4, 5])"),
        ("function adder(n: number) { return (m: number) => m + n; }", "adder(2)(3)"),
        ("function down(n: number): number { return n < 1 ? 0 : down(n - 1); }", "down(3)"),
        ("function twice(n: number) { return n * 2; }", "twice(4)"),
        ("function row(n: number): number[] { return SIZES.map((s) => s * n); }", "row(4).length"),
        ("function p(n: number): number { return q(n) + 1; }\nfunction q(n: number): number { return at(n); }", "p(1)"),
        ("export function thrice(n: number) { return n * 2; }", "thrice(4)"),
        ("async function later(n: number): Promise<number> { return n; }", "typeof later(1)"),
    ];
    let src = SRC.replace(
        "  const two",
        "  later0().then((n) => console.log(n));\n  console.log(SIZES.map((s) => s + 1).length);\n  const two",
    ) + "async function later0(): Promise<number> { return 1; }\n";
    let calls: Vec<&str> = kinds.iter().map(|k| k.1).collect();
    let texts: Vec<&str> = kinds.iter().map(|k| k.0).collect();
    let used = format!("{src}\n{}\n", texts.join("\n"))
        .replace("log(two,", &format!("log(two, {},", calls.join(", ")));
    let again = used.replace("\"a\"", "\"c\"").replace("n * 2", "n * 3");
    let mut d = Differential::start(&[("main.velt", &src)]).expect("the program builds");
    for (step, edit) in [("used", &used), ("again", &again), ("gone", &src)] {
        let out = d.reload(&[("main.velt", edit)]);
        assert!(matches!(out, Reload::Warm), "{step}: {out:?}");
    }
}

/// A function whose name code around it means something else by, or that others see all at once: cold.
#[test]
fn a_function_with_a_name_there_already_is_cold() {
    for (what, src, more) in [
        ("a global", "function main() { console.log(parseInt(\"4\")); }\n", "function parseInt(s: string): number { return s.length; }\n"),
        ("a type", "interface Box { n: number }\nfunction main() { const b: Box = { n: 1 }; console.log(b.n); }\n", "function Box(): number { return 1; }\n"),
        ("the start", "export function start() { console.log(1); }\nfunction main() { start(); }\n", "function start(n: number) { console.log(n); }\n"),
    ] {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            d.reload(&[("main.velt", &format!("{src}{more}"))])
        }));
        assert!(!matches!(out, Ok(Reload::Warm)), "{what}: {out:?}");
    }
    let side = "export function a(): number { return 1; }\n";
    let main = "import * as side from \"./side\";\nfunction main() { console.log(side.a()); }\n";
    let mut d = Differential::start(&[("main.velt", main), ("side.velt", side)]).expect("builds");
    let more = format!("{side}export function b(): number {{ return 2; }}\n");
    let out = d.reload(&[("side.velt", &more)]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
}

/// What is wrong in the new function, its signature too, is the cold front end's to report.
#[test]
fn a_function_more_with_an_error_is_cold() {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    for (what, more) in [
        ("a type", "function wrong(n: Nope): number { return 1; }"),
        (
            "a parameter",
            "function wrong(n: number, n: number): number { return n; }",
        ),
        (
            "a default",
            "function wrong(n: number = \"a\"): number { return n; }",
        ),
        ("a body", "function wrong(): number { return \"a\"; }"),
        ("two of a name", "function wrong() {}\nfunction wrong() {}"),
    ] {
        let out = d.reload(&[("main.velt", &format!("{SRC}{more}\n"))]);
        assert!(matches!(out, Reload::Refused(_)), "{what}: {out:?}");
    }
}
