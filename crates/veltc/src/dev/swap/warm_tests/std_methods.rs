//! Saves that put the first use of a method of std's in, and take it out again: the function it is, and
//! what it calls, come to the program and leave it, which says nothing about the other functions.

use super::{Differential, Reload};

/// A program of two files with `text` in place of the string that `label` gives.
fn program(text: &str) -> String {
    format!(
        "import {{ Row, title, total }} from \"./rows\";
function label(r: Row): string {{ return {text}; }}
function main(): void {{
  const rows = [new Row(\"a\", 1), new Row(\"b\", 2)];
  for (const r of rows) {{ console.log(label(r), title(r), total(rows)); }}
}}
"
    )
}

/// Functions that read fields across calls, by names that std's own objects have too.
const ROWS: &str = "export class Row {
  constructor(public name: string, public count: number) {}
}
export interface Part { start: number; end: number; text: string; len: number; out: string; index: number }
function note(p: Part): string { return p.text + p.start; }
export function title(r: Row): string {
  const p: Part = { start: 0, end: r.count, text: r.name, len: 1, out: r.name, index: 0 };
  return `${p.text} ${note(p)} ${p.out} ${p.end} ${p.len} ${p.index}`;
}
export function total(rows: Row[]): number {
  let sum = 0;
  for (const r of rows) { sum += r.count; }
  return sum;
}
";

/// The functions that each save of `texts` lowered again, from a program with the first of them. Every
/// one is spliced into the kept lowering, and is a cold build's program (`Differential::reload`).
fn lowered(texts: &[&str]) -> Vec<Vec<String>> {
    let first = program(texts[0]);
    let mut d = Differential::start(&[("main.velt", &first), ("rows.velt", ROWS)])
        .expect("the program builds");
    let save = |t: &&str| {
        let out = d.reload(&[("main.velt", &program(t))]);
        assert!(matches!(out, Reload::Warm), "{t}: {out:?}");
        assert_eq!(d.whole, None, "{t}: lowered whole");
        d.again.clone()
    };
    texts[1..].iter().map(save).collect()
}

/// Out, in and out again of a program that had it when it was checked: each time the functions of the
/// edited file and the method's own. (The first use of all is checked cold, which loads the method.)
#[test]
fn the_first_use_of_a_string_method_lowers_that_method_and_its_callers() {
    for method in [
        "r.name.toUpperCase()",
        "r.name.trimEnd()",
        "r.name.padStart(4)",
    ] {
        let saves = lowered(&[method, "r.name", method, "r.name", method]);
        for s in &saves {
            eprintln!("{method}: {}: {s:?}", s.len());
            assert!(
                s.iter()
                    .all(|f| !f.contains("title") && !f.contains("total")),
                "{s:?}"
            );
            assert!(s.len() <= 21, "{method}: {s:?}");
        }
    }
}

/// A program whose `shown`, in a file of its own, reads a field across a call of a function value, and
/// whose `changed`, which such a call may run, has `body`. `replace` writes the field, and else is only
/// called by name by the program's own statements.
fn read_across(body: &str) -> [String; 2] {
    let main = format!(
        "import {{ shown, sized, kept, Part }} from \"./parts\";
function replace(p: Part): void {{ p.inner = {{ text: \"b\" }}; }}
function resize(p: Part): void {{ p.size += 1; }}
function changed(p: Part): void {{ {body} }}
const p: Part = {{ inner: {{ text: \"a\" }}, size: 1 }};
replace(p);
resize(p);
kept.push(() => changed(p));
console.log(shown(p, kept[0]!), sized(p), p.inner.text, p.size);
"
    );
    let parts = "export interface Part { inner: { text: string }; size: number }
export const kept: (() => void)[] = [];
export function shown(p: Part, run: () => void): string {
  const inner = p.inner;
  run();
  return `${inner.text} ${p.inner.text}`;
}
export function sized(p: Part): number { return p.size; }
";
    [main, parts.to_string()]
}

/// A save after which a call of an unknown function may write a field lowers again the functions of
/// other files that were built as if none did; one that takes the write out, too. One that may write
/// another field doesn't.
#[test]
fn an_edit_that_lets_a_call_write_a_field_lowers_the_readers_of_that_field() {
    let first = read_across("console.log(p.size);");
    let mut d = Differential::start(&[("main.velt", &first[0]), ("parts.velt", &first[1])])
        .expect("the program builds");
    let mut save = |body: &str| {
        let out = d.reload(&[("main.velt", &read_across(body)[0])]);
        assert!(matches!(out, Reload::Warm), "{body}: {out:?}");
        assert_eq!(d.whole, None, "{body}: lowered whole");
        d.again.iter().any(|f| f.contains("shown"))
    };
    assert!(save("replace(p);"), "the first write");
    assert!(!save("replace(p); console.log(1);"), "a second save of it");
    assert!(save("console.log(p.size);"), "the write taken out");
    assert!(!save("resize(p);"), "a field that `shown` doesn't read");
}

/// A field that a type gets later, after functions asked about its others, and that is written then: the
/// new declaration is everyone's, and each version is a fresh build's.
#[test]
fn a_field_added_and_written_after_others_were_asked_about_is_the_program_of_a_fresh_build() {
    let program = |field: &str, value: &str, body: &str| {
        format!(
            "interface Part {{ {field}inner: {{ text: string }} }}
function shown(p: Part, run: () => void): string {{ const i = p.inner; run(); return i.text + p.inner.text; }}
function changed(p: Part): void {{ {body} }}
function main(): void {{
  const p: Part = {{ {value}inner: {{ text: \"a\" }} }};
  console.log(shown(p, () => changed(p)));
}}
"
        )
    };
    let first = program("", "", "console.log(1);");
    let mut d = Differential::start(&[("main.velt", &first)]).expect("the program builds");
    let (field, value) = ("other: { text: string }; ", "other: { text: \"o\" }, ");
    // Compared with a cold build, warm or not (`Differential::reload`).
    for body in [
        "console.log(1);",
        "p.other = { text: \"c\" };",
        "p.inner = p.other;",
    ] {
        d.reload(&[("main.velt", &program(field, value, body))]);
    }
    d.reload(&[("main.velt", &first)]);
}
