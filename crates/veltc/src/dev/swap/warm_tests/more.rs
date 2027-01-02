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
    // (As a library of components does it: the props are held as `any`, and seen as another type.)
    let maker = "type Inside = { slots?: number };
function inside(x: any): number { const i = x as Inside; i.slots = 1; return i.slots; }
function made<P>(f: (p: P) => number): (p: P) => number {
  return (p: P) => { const tag: any = p; return f(p) + (tag.slots !== undefined ? inside(tag) : 0); };
}
const First = made<{ first: number }>((p) => p.first);
";
    let src = SRC
        .replacen("const SIZES", &format!("{maker}const SIZES"), 1)
        .replace("log(two,", "log(two, First({ first: 1 }),");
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
            let found = series(&src, place, (more, n), edit);
            // (Its props were the one type whose objects `made` gives to an `any`: with them goes what those answer.)
            let goes = ["gone: the edit changes the program's extra keys"];
            if more.contains("made<Props>") && found == goes {
                continue;
            }
            cold.extend(found.iter().map(|why| format!("{more} before {place}: {why}")));
        }
    }
    assert!(cold.is_empty(), "{cold:#?}");
}

/// In a program that views objects as other types.
#[test]
fn one_more_beside_views_is_warm() {
    let src = "type P = { a: number; b: string }; type V = { a: number };
function view(p: P): number { const v = p as unknown as V; v.a = 5; return p.a; }
function made<P>(f: (p: P) => number): (p: P) => number { return (p: P) => f(p); }
function main() { const two = view({ a: 1, b: \"b\" }); console.log(two); }
";
    for (more, call) in [
        (
            "interface Props { n: number }\nconst Count = made<Props>((p) => p.n);",
            "Count({ n: 2 })",
        ),
        (
            "const Count = made<{ n: number }>((p) => p.n);",
            "Count({ n: 2 })",
        ),
        ("type Side = { left: number };", "3"),
        ("const MOST = 40;", "MOST"),
        ("const triple = (n: number) => n * 3;", "triple(3)"),
        ("function triple(n: number) { return n * 3; }", "triple(3)"),
    ] {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        let next = src
            .replacen("function main", &format!("{more}\nfunction main"), 1)
            .replace("log(two", &format!("log({call}, two"));
        let out = d.reload(&[("main.velt", &next)]);
        assert!(matches!(out, Reload::Warm), "{more}: {out:?}");
        // (A call of one that may run code of its own changes what is said of `main`.)
        let whole = d.whole.as_deref();
        let of_main = Some("the edit changes the interface of main");
        assert!(whole.is_none() || whole == of_main, "{more}: {whole:?}");
    }
}

/// A type that nothing names yet, by itself and with an edit of a body.
#[test]
fn a_type_more_alone_is_warm() {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    for more in [
        "type Side = { left: number };",
        "type Side = { left: number }; type Both = Side | string;",
        "type Ring = { next: Ring | null; of: number };",
        "type Pair<A, B = A> = { a: A; b: B }; type Two = Pair<number, string>;",
        "type Call = (n: number, ...rest: string[]) => void; type Calls = Call[];",
        "type Part = Partial<{ a: number; b: string }>; type Keys = keyof Part;",
        "type Named = \"a\" | \"b\" | 3; type Row = [Named, number];",
        "type Json = string | number | Json[] | { [k: string]: Json };",
        "type Cond<T> = T extends string ? 1 : 2; type One = Cond<number>;",
        "interface Base { n: number } interface More extends Base { m(x: number): string; readonly r?: Base }",
        "interface Of<T> { of: T; all(f: (t: T) => T): Of<T>[] }",
        "interface Size { wide: number }",
        "",
    ] {
        let alone = format!("{SRC}{more}\n");
        for text in [&alone, &alone.replace("log(two", "log(3, two")] {
            let out = d.reload(&[("main.velt", text)]);
            assert!(matches!(out, Reload::Warm), "{more}: {out:?}");
        }
    }
    let src =
        "function at(n: number): number { return n; }\nfunction main() { console.log(at(1)); }\n";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let next = src.replace("log(at", "log(3, at") + "type Side = { left: number };\n";
    let out = d.reload(&[("main.velt", &next)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
}

/// Saves between which a new definition has the same code and says something else outside it, or the cold check
/// reports it.
#[test]
fn what_one_says_outside_its_code_is_no_literal() {
    let src = "function main() { console.log(1); }\n";
    let with =
        |more: &str, call: &str| src.replace("log(1)", &format!("log({call})")) + more + "\n";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    for (more, call, taken) in [
        (
            "function f(n: number = 1): number { return n + 1; }",
            "f()",
            true,
        ),
        (
            "function f(n: number = 2): number { return n + 1; }",
            "f()",
            true,
        ),
        (
            "function f(n: i32 = 2): number { return n + 1; }",
            "f()",
            true,
        ),
        ("const c: number = 7;", "c", true),
        ("const c: i64 = 7;", "c", true),
        ("const c: number | string = 7;", "c", true),
        ("type T = { a: number };", "2", true),
        ("type T = { a: string };", "2", true),
        ("type T = { a: Nope };", "2", false),
        ("type T = `a${string}`;", "2", false),
        ("interface T { a: number }", "2", true),
        ("interface T { a: Nope }", "2", false),
    ] {
        let out = d.reload(&[("main.velt", &with(more, call))]);
        // (One whose type is another is everyone's to know: cold too.)
        assert!(taken || !matches!(out, Reload::Warm), "{more}: {out:?}");
    }
}

/// One that the kept check has is taken out, with its use, put back, edited and taken out again.
#[test]
fn one_that_was_there_is_taken_out_warm() {
    let maker = "function made<P>(f: (p: P) => number): (p: P) => number { return (p: P) => { const tag: any = p; return f(p) + (tag.k === 1 ? 1 : 0); }; }\n";
    let mut cold = vec![];
    for (more, n, edit) in [
        ("function wide(n: number): number { return n * 2; }", "wide(3)", ("n * 2", "n * 3")),
        ("function each(n: number): number[] { return SIZES.map((s) => { if (s > 8) throw new Error(\"e\"); return s * n; }); }", "each(3).length", ("s * n", "s + n")),
        ("const MOST = 40;", "MOST", ("40", "41")),
        ("const NAMES = [\"a\", \"b\"];", "NAMES.length", ("\"b\"", "\"b\", \"c\"")),
        ("interface Props { n: number }\nconst Count = made<Props>((p) => p.n + 1);", "Count({ n: 2 })", ("p.n + 1", "p.n + 2")),
        ("type Side = \"left\" | \"right\";\nfunction at0(s: Side) { return s === \"left\" ? 0 : 1; }", "at0(\"left\")", ("? 0", "? 2")),
    ] {
        let without = SRC.replacen("const SIZES", &format!("{maker}const SIZES"), 1);
        let with = without
            .replacen("let seen", &format!("{more}\nlet seen"), 1)
            .replace("log(two,", &format!("log(two, {n},"));
        let unused = with.replace(&format!("log(two, {n},"), "log(two,");
        let edited = with.replacen(edit.0, edit.1, 1);
        assert!(edited != with && unused != with);
        let mut d = Differential::start(&[("main.velt", &with)]).expect("the program builds");
        for (what, text) in [
            ("gone", &without),
            ("back", &with),
            ("gone again", &without),
            ("back edited", &edited),
            ("unused", &unused),
            ("gone at last", &without),
        ] {
            if let Reload::Refused(why) = d.reload(&[("main.velt", text)]) {
                cold.push(format!("{more}: {what}: {why}"));
            }
        }
    }
    assert!(cold.is_empty(), "{cold:#?}");
}

/// One that is gone and still named, by its file or another, is the cold front end's to report.
#[test]
fn one_that_is_gone_and_still_named_is_cold() {
    let side = "export function a(n: number): number { return n; }\nexport function b(): number { return 2; }\n";
    let main = "import { a, b } from \"./side\";\nfunction main() { console.log(a(1), b()); }\n";
    let gone = side.lines().next().expect("a line");
    let mut d = Differential::start(&[("main.velt", main), ("side.velt", side)]).expect("builds");
    let fewer = main.replace("{ a, b }", "{ a }").replace(", b()", "");
    let out = d.reload(&[("main.velt", &fewer), ("side.velt", gone)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        d.reload(&[("main.velt", main), ("side.velt", gone)])
    }));
    assert!(!matches!(out, Ok(Reload::Warm)), "{out:?}");
}

/// What a file keeps to itself no other can name, whatever it imports of it.
#[test]
fn one_of_a_files_own_is_taken_out_warm() {
    let side = "export function a(n: number): number { return n; }\nfunction own(n: number): number { return n + 1; }\n";
    let main = "import * as side from \"./side\";\nfunction main() { console.log(side.a(1)); }\n";
    let first = side.lines().next().expect("a line");
    for (own, warm) in [("function own", true), ("export function own", false)] {
        let side = side.replace("function own", own);
        let mut d =
            Differential::start(&[("main.velt", main), ("side.velt", &side)]).expect("builds");
        let out = d.reload(&[("side.velt", first)]);
        assert_eq!(matches!(out, Reload::Warm), warm, "{own}: {out:?}");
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

/// The text of a list of a type parameter's values asks whether the program has an interface: one more is no other answer,
/// the first one is.
#[test]
fn an_interface_more_is_checked_from_the_kept_check_where_there_was_one() {
    let src = "function shown<T>(xs: T[]): string { return `${xs}`; }
function main() { console.log(shown([1, 2]), 0); }
";
    let one = format!("interface One {{ a: number; }}\n{src}");
    let more = |src: &str| {
        let used = src.replace(", 0); }", ", sum({ x: 1, y: 2 })); }");
        used + "interface Two { x: number; y: number; }\nfunction sum(t: Two): number { return t.x + t.y; }\n"
    };
    let mut d = Differential::start(&[("main.velt", &one)]).expect("the program builds");
    for text in [&more(&one), &one, &more(&one)] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
    }
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &more(src))]);
    assert!(
        matches!(&out, Reload::Refused(why) if why.contains("a type that code asked about")),
        "{out:?}"
    );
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

/// What the save before had more is gone, and a constant comes that the initializer of another needs: the numbers
/// of the one save say nothing in the next.
#[test]
fn others_after_those_of_the_save_before() {
    let src = "const list: number[] = [1];
function at(i: number): number { return list[i] ?? 0; }
const base = at(0);
function mid(n: number): number { return n + base; }
const top1 = { v: mid(2) };
function main() { console.log(at(0), mid(1), top1.v); }
";
    let first = src
        .replace("function main", "interface K3 { q: number }\ntype K5 = K3 | null;\nfunction k6(x: K5): number { return x === null ? 0 : x.q; }\nfunction main")
        .replace("top1.v)", "top1.v, k6({ q: 2 }))");
    let second =
        format!("const k1 = [3, 4];\n{src}").replace("mid(2)", "mid(`${k1.length}`.length)");
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    for text in [&first, &second, &first, &src.to_string(), &second] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
    }
}

/// One in the place of another of the save before, whose code is the same but for a literal: its name is another.
#[test]
fn one_in_the_place_of_the_last_has_its_own_name() {
    let src = "function main() { console.log(1); }\n";
    let with = |name: &str, n: u32, call: &str| {
        let more = format!("function {name}(n: number): number {{ if (n > 90) {{ throw new Error(\"{name}\"); }} return n + {n}; }}\n");
        src.replace("log(1)", &format!("log({call})")) + &more
    };
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    for text in [
        with("one", 1, "one(1), one.name"),
        with("one", 2, "one(1), one.name"),
        with("two", 2, "two(1), two.name"),
        with("two", 3, "two(1), two.name"),
        with("six", 4, "six(1)"),
        with("ten", 5, "ten(1)"),
        with("ten", 6, "ten(1)"),
        with("nil", 7, "1"),
        with("nix", 8, "1"),
    ] {
        let out = d.reload(&[("main.velt", &text)]);
        assert!(matches!(out, Reload::Warm), "{text}: {out:?}");
    }
    let constant = |name: &str, n: u32| {
        format!("{src}const {name} = {n};\n").replace("log(1)", &format!("log({name})"))
    };
    for text in [
        constant("a", 1),
        constant("a", 2),
        constant("b", 2),
        constant("b", 3),
        constant("c", 4),
    ] {
        let out = d.reload(&[("main.velt", &text)]);
        assert!(matches!(out, Reload::Warm), "{text}: {out:?}");
    }
}
