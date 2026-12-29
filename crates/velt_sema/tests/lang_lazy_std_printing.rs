//! What `console.log` needs of std is checked only for a program that may print such a value: the
//! float printer, the line breaking of containers, the run-time formatter (lang_lazy_std.rs has the
//! rest of the code checked on demand).

mod common;

use common::programs::{ok_src, ok_src_prebuilt};
use velt_sema::hir::{Def, Program};

/// The names of the unchecked definitions of `p`.
fn unchecked(p: &Program) -> Vec<String> {
    let mut out: Vec<String> = (p.unchecked.iter())
        .map(|d| match p.def(*d) {
            Def::Fn(f) => {
                assert!(f.body.block.stmts.is_empty() && f.body.block.value.is_none());
                f.name.clone()
            }
            Def::Global(g) => g.name.clone(),
            _ => panic!("an unchecked definition is a function or a constant"),
        })
        .collect();
    out.sort();
    out
}

#[test]
fn a_printed_float_without_the_prebuilt_printer_checks_it() {
    // A build with no prebuilt object of std's float printing (no clang, or a cold cache; as
    // `ok_src` checks) checks that printing where live code may print a float. Its table of
    // powers of ten is a `u64[]`, so an array type is live and the array's printing shape is
    // checked too. With the object linked, neither is.
    let shortest = "std/lang/hooks/number_shortest::shortestText".to_string();
    let array = "std/lang/hooks/inspect::inspectArray".to_string();
    let src = "function main() {\n  console.log({ a: 1 });\n}\n";
    let cold = unchecked(&ok_src(src));
    assert!(
        !cold.contains(&shortest) && !cold.contains(&array),
        "{cold:?}"
    );
    let warm = unchecked(&ok_src_prebuilt(src));
    assert!(warm.contains(&array), "{array} is checked");
}

#[test]
fn line_breaking_is_checked_once_a_container_may_be_printed_at_the_top_level() {
    // `console.log`'s line breaking (std/lang/hooks/inspect_layout.velt): lowering calls it after
    // each top-level value that may hold containers (velt_vir `format_top_inspect`), so it is
    // checked once live code prints one or makes text of one; not for a
    // class nothing prints, a printed number, or std's own throws and nested printing.
    let layout = "std/lang/hooks/inspect_layout::inspectLayout";
    let checked = |p: &Program| {
        p.defs
            .iter()
            .any(|d| matches!(d, Def::Fn(x) if x.name == layout))
            && !unchecked(p).contains(&layout.to_string())
    };
    let class = "class P {\n  x: number = 1;\n}\n";
    for (body, wanted) in [
        ("console.log(new P());", true),
        ("console.log([1, 2, 3]);", true),
        ("const s = `${new P()}`;\n  console.log(s.length);", true),
        ("const p = new P();\n  console.log(p.x);", false),
        ("console.log(1.5);", false),
        ("console.log(\"text\");", false),
        // An `any` is inspected by `console.log`, a union or an option by what it may hold.
        ("const a: any = { a: 1 };\n  console.log(a.a);", true),
        ("const u: string | number[] = [1, 2];\n  console.log(u);", true),
        ("const o: P | null = new P();\n  console.log(o);", true),
        // Not for what prints as a scalar whichever member it is, nor for the text of an
        // `any`, which is JavaScript's `ToString` (std's `anyText`), never the inspected form:
        // std's own text of a number held by an `any` and its templates of literal unions
        // (`"AM" | "PM"`) are in nearly every program.
        ("const a: any = { a: 1 };\n  console.log(a.a as number);", false),
        ("const a: any = [1, [2]];\n  console.log(String(a), `${a}`);", false),
        ("const h: \"AM\" | \"PM\" = \"AM\";\n  const n: number | null = 1;\n  console.log(`${h}${n}`, h, n);", false),
        ("console.log(new Date(0).toLocaleTimeString());", false),
        // A format string known only as the program runs (#4542): std inspects what its
        // arguments may hold, so only arguments that may hold an object need the layout.
        (
            "const g = (f: string): void => console.log(f, 1, \"s\", true);\n  g(\"%d\");",
            false,
        ),
        (
            "const n: number | null = 1;\n  const g = (f: string): void => console.log(f, n);\n  g(\"%s\");",
            false,
        ),
        (
            "const g = (f: string): void => console.log(f, new P());\n  g(\"%s\");",
            true,
        ),
        ("const f: any = \"%s\";\n  console.log(f, [1]);", true),
    ] {
        let src = format!("{class}function main() {{\n  {body}\n}}\n");
        assert_eq!(checked(&ok_src(&src)), wanted, "{src}");
    }
    // `JSON.parse<T>` throws a `JsonError` inside std, which holds no container a program throws:
    // a program that parses and prints a number loads none of the layout.
    let src = "type Q = { x: number };\nfunction main() {\n  const q = JSON.parse<Q>(\"{\\\"x\\\": 1}\");\n  console.log(q.x);\n}\n";
    assert!(!checked(&ok_src(src)), "{src}");
}

#[test]
fn a_constant_format_string_is_formatted_when_compiling() {
    // `console.log(f, x)` (#4542): a variable of a string literal type holds its text, which sema
    // splits when compiling, as a literal's; only a string known as the program runs loads std's
    // run-time formatter (std/lang/hooks/console_format_plan.velt and the writers of the line).
    let runtime = "std/lang/hooks/console_format_plan::consoleFormats";
    let loaded = |src: &str| {
        let p = ok_src(src);
        p.defs
            .iter()
            .any(|d| matches!(d, Def::Fn(x) if x.name == runtime))
            && !unchecked(&p).contains(&runtime.to_string())
    };
    let constant = "const LINE = \"%s=%d\";\nfunction main() {\n  const f = \"n=%d\";\n  console.log(f, 1);\n  console.log(LINE, \"k\", 2);\n}\n";
    assert!(!loaded(constant), "{constant}");
    let param = "function show(f: string) {\n  console.log(f, 1);\n}\nfunction main() {\n  show(\"n=%d\");\n}\n";
    assert!(loaded(param), "{param}");
    // A string's conversions (`%d` parses it) are checked only for a line with a string argument.
    let text = "std/lang/hooks/console_format_typed::textArg";
    let texts = |src: &str| !unchecked(&ok_src(src)).contains(&text.to_string());
    assert!(!texts(param), "{text} is checked: {param}");
    let string = "function show(f: string) {\n  console.log(f, 1, \"s\");\n}\nfunction main() {\n  show(\"%d %d\");\n}\n";
    assert!(texts(string), "{text} is not checked: {string}");
    // The writer of arguments as `any` (and its inspect) only for a line with such an argument.
    let line = "std/lang/hooks/console_format_value::consoleFormatLine";
    let lines = |src: &str| {
        let p = ok_src(src);
        p.defs
            .iter()
            .any(|d| matches!(d, Def::Fn(x) if x.name == line))
            && !unchecked(&p).contains(&line.to_string())
    };
    assert!(!lines(string), "{line} is checked: {string}");
    let object = "function show(f: string) {\n  console.log(f, [1]);\n}\nfunction main() {\n  show(\"%o\");\n}\n";
    assert!(lines(object), "{line} is not checked: {object}");
}
