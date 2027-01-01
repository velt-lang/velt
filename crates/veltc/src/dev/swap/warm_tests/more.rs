//! A function more in a file, at its end and between others.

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

/// The same between others: before a function, a variable and an import's end, one after another, while code
/// after it is edited too.
#[test]
fn a_function_more_between_others_is_warm() {
    let more = "function shown(n: number): string {\n  // It.\n  return `<${n}>`;\n}\n\n";
    for place in ["const SIZES", "let seen", "function at", "function main"] {
        let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
        let alone = SRC.replacen(place, &format!("{more}{place}"), 1);
        let used = alone.replace("log(two,", "log(two, shown(two),");
        let body = used.replace("  // It.\n", "  if (n > 8) { throw new Error(\"big\"); }\n");
        let after = body.replace("`${two}!`", "`${two}?`");
        for (what, edit) in [
            ("used at once", &used),
            ("body", &body),
            ("code after it", &after),
            ("unused", &alone),
            ("gone", &SRC.to_string()),
            ("there again", &used),
        ] {
            let out = d.reload(&[("main.velt", edit)]);
            assert!(
                matches!(out, Reload::Warm),
                "{what} before {place}: {out:?}"
            );
        }
    }
}

/// `more` before `place` of [`SRC`], used as `n`, a number; then `edit`ed, unused and taken out, each like a
/// cold build. What was cold, and why.
fn series(src: &str, place: &str, (more, n): (&str, &str), edit: (&str, &str)) -> Vec<String> {
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let alone = src.replacen(place, &format!("{more}\n{place}"), 1);
    let used = alone.replace("log(two", &format!("log({n}, two"));
    let edited = used.replacen(edit.0, edit.1, 1);
    assert!(used != alone && edited != used);
    let mut cold = vec![];
    for (what, text) in [
        ("used", &used),
        ("edited", &edited),
        ("used", &used),
        ("alone", &alone),
        ("gone", &src.to_string()),
        ("again", &used),
    ] {
        match d.reload(&[("main.velt", text)]) {
            Reload::Warm => {}
            Reload::Refused(why) => cold.push(format!("{what}: {why}")),
        }
    }
    cold
}

/// Constants, interfaces and type aliases, alone and with each other.
#[test]
fn constants_and_types_more_are_warm() {
    let maker =
        "function made<P>(f: (p: P) => number): (p: P) => number { return (p: P) => f(p); }\n";
    let src = SRC.replacen("const SIZES", &format!("{maker}const SIZES"), 1);
    let mut cold = vec![];
    for (more, n, edit) in [
        ("const MOST = 40;", "MOST", ("40", "41")),
        ("const NAMES = [\"a\", \"b\"];", "NAMES.length", ("\"b\"", "\"b\", \"c\"")),
        ("const CARD = { gap: 5, wide: 2 };", "CARD.gap", ("gap: 5", "gap: 6")),
        ("interface Size { wide: number }\nfunction wide(s: Size) { return s.wide; }", "wide({ wide: 3 })", ("s.wide;", "s.wide + 1;")),
        ("type Pair = [number, number];\nfunction sum(p: Pair) { return p[0] + p[1]; }", "sum([1, 2])", ("+ p[1]", "- p[1]")),
        ("type Side = \"left\" | \"right\";\nfunction at0(s: Side) { return s === \"left\" ? 0 : 1; }", "at0(\"left\")", ("? 0", "? 2")),
        ("const triple = (n: number) => n * 3;", "triple(3)", ("* 3", "* 4")),
        ("interface Props { n: number }\nconst Count = made<Props>((p) => p.n + 1);", "Count({ n: 2 })", ("p.n + 1", "p.n + 2")),
        ("interface Props { n: number; by?: number }\nconst Count = made<Props>((p) => p.n + (p.by ?? 1));", "Count({ n: 2, by: 3 })", ("p.n + ", "p.n - ")),
    ] {
        for place in ["let seen", "function main"] {
            for why in series(&src, place, (more, n), edit) {
                cold.push(format!("{more} before {place}: {why}"));
            }
        }
    }
    assert!(cold.is_empty(), "{cold:#?}");
}

/// In a program that views objects as other types a new type, or a constant that a call makes, may add a view:
/// refused before anything is checked. Functions and other constants are taken.
#[test]
fn one_that_may_add_views_is_refused_at_once() {
    let src = "type P = { a: number; b: string }; type V = { a: number };
function view(p: P): number { const v = p as unknown as V; v.a = 5; return p.a; }
function made<P>(f: (p: P) => number): (p: P) => number { return (p: P) => f(p); }
function main() { const two = view({ a: 1, b: \"b\" }); console.log(two); }
";
    for (more, call, at_once) in [
        (
            "interface Props { n: number }\nconst Count = made<Props>((p) => p.n);",
            "Count({ n: 2 })",
            true,
        ),
        (
            "const Count = made<{ n: number }>((p) => p.n);",
            "Count({ n: 2 })",
            true,
        ),
        ("type Side = { left: number };", "3", true),
        ("const MOST = 40;", "MOST", false),
        ("const triple = (n: number) => n * 3;", "triple(3)", false),
        (
            "function triple(n: number) { return n * 3; }",
            "triple(3)",
            false,
        ),
    ] {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        let next = src
            .replacen("function main", &format!("{more}\nfunction main"), 1)
            .replace("log(two", &format!("log({call}, two"));
        let out = d.reload(&[("main.velt", &next)]);
        match &out {
            Reload::Refused(why) if at_once => {
                assert!(why.contains("may add views of objects"), "{more}: {why}");
            }
            _ => assert!(matches!(out, Reload::Warm) && !at_once, "{more}: {out:?}"),
        }
    }
}

/// One that another file imports with the same save, then no longer.
#[test]
fn one_more_that_another_file_imports_is_warm() {
    let side = "export function a(n: number): number { return n; }\n";
    let main =
        "import { a } from \"./side\";\nfunction main() { const two = 2; console.log(a(two)); }\n";
    let component =
        "export interface Props { n: number }\nexport const made = (p: Props) => p.n * 2;\n";
    let mut d = Differential::start(&[("main.velt", main), ("side.velt", side)]).expect("builds");
    let with = |names: &str, call: &str| {
        (main.replace("{ a }", names)).replace("a(two)", &format!("a(two), {call}"))
    };
    let (more, uses) = (
        format!("{component}{side}"),
        with("{ a, made }", "made({ n: 3 })"),
    );
    let typed = with("{ a, made, Props }", "made({ n: 3 } as Props)");
    for (what, main, side) in [
        ("imported", &uses, &more),
        ("edited", &uses, &more.replace("* 2", "* 3")),
        ("its type too", &typed, &more),
        ("gone", &main.to_string(), &side.to_string()),
        ("again", &uses, &more),
    ] {
        let out = d.reload(&[("main.velt", main), ("side.velt", side)]);
        assert!(matches!(out, Reload::Warm), "{what}: {out:?}");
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
        let out = d.reload(&[("main.velt", &format!("{src}{more}"))]);
        assert!(matches!(out, Reload::Refused(_)), "{what}: {out:?}");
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

/// An array's method with a callback in the new function, in a program that makes text of an `any`: std has a
/// class for a tuple's elements, which no `any` holds.
#[test]
fn one_with_a_callback_is_as_cold() {
    let src = "function shown(v: any): string { return `${v}`; }
function main() { console.log(shown(1), 0); }
";
    for (more, call) in [
        (
            "function sum(xs: number[]): number { return xs.reduce((a, x) => a + x, 0); }",
            "sum([1, 2])",
        ),
        (
            "function twice(xs: number[]): number { return xs.map((x) => x * 2).length; }",
            "twice([1, 2])",
        ),
    ] {
        let next = src.replace(", 0); }", &format!(", {call}); }}")) + more + "\n";
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        for text in [&next, &src.to_string(), &next] {
            let out = d.reload(&[("main.velt", text)]);
            assert!(matches!(out, Reload::Warm), "{more}: {out:?}");
        }
    }
}

/// What one alone reached of std goes with it, used before or not: code that is kept may call it.
#[test]
fn what_one_reached_of_std_goes_with_it() {
    let src = "function shown(v: any): string { return `${v}`; }
class Old { n = 1; }
function guard(f: () => number): number { try { return f(); } catch (e) { return -1; } }
function main() { console.log(shown(new Old()), guard(() => 1), 0); }
";
    for (more, call) in [
        ("function bad(n: number): number { if (n > 0) { throw new RangeError(\"x\" + n); } return n; }", "bad(0)"),
        ("function sized(): number { return new Map([[1, 2]]).size; }", "sized()"),
        ("function listed(): number { const xs = [[1], [2]]; console.log(xs); return xs.length; }", "listed()"),
        ("type Ring = { next: Ring | null }; function ring(): number { const r: Ring = { next: null }; r.next = r; return [r].reduce((a, x) => a + (x.next === x ? 1 : 0), 0); }", "ring()"),
    ] {
        let with = format!("{src}{more}\n");
        let used = with.replace("1), 0)", &format!("1), {call})"));
        assert!(used != with);
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        let src = src.to_string();
        for text in [&with, &src, &used, &with, &src, &used, &src] {
            _ = d.reload(&[("main.velt", text)]);
        }
    }
}
