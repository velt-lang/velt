//! A save that changes the names an import takes of its module binds them again and checks the bodies that
//! name them (velt_sema `kept_imports.rs`). `Differential` compares each version with a cold build.

use super::differential::{Differential, Reload};

const UI: &str = "export interface Part { show(): string }
export class Button implements Part { constructor(public text: string) {} show(): string { return `[${this.text}]`; } }
export class Switch implements Part { on = true; show(): string { return this.on ? \"on\" : \"off\"; } }
export type Size = { w: number };
export const GAP = 4;
export function wide(s: Size): number { return s.w * GAP; }
export class Map { size = 77; }
export namespace shapes { export interface Side { n: number } }
";

/// Has start-up code, and is loaded by `other.velt` before `main.velt` takes a value of it.
const STARTS: &str = "export type Started = { at: number };
console.log(\"starts\");
export function started(): Started { return { at: 1 }; }
";

const OTHER: &str = "import { started } from \"./starts\";
import { Switch } from \"./ui\";
export function other(): string { return new Switch().show() + started().at; }
export function more(): number { return 5; }
";

const MAIN: &str = "import { Button } from \"./ui\";
import { other } from \"./other\";
import { type Started } from \"./starts\";
function at(s: Started): number { return s.at; }
function shown(): string {
  return new Button(\"a\").show();
}
function counted(): number { const m = new Map<string, number>(); m.set(\"a\", 1); return m.size; }
function main() {
  console.log(shown(), other(), at({ at: 2 }), counted());
}
";

fn start() -> Differential {
    let files = [
        ("main.velt", MAIN),
        ("other.velt", OTHER),
        ("starts.velt", STARTS),
        ("ui.velt", UI),
    ];
    Differential::start(&files).expect("the program builds")
}

/// `MAIN` with each `from` made its `to`.
fn with(edits: &[(&str, &str)]) -> String {
    edits.iter().fold(MAIN.to_string(), |text, (from, to)| {
        assert!(text.contains(from), "{from}");
        text.replacen(from, to, 1)
    })
}

/// Is `text` a warm reload of `d` that lowers a few functions alone?
fn warm(d: &mut Differential, text: &str) {
    let out = d.reload(&[("main.velt", text)]);
    assert!(matches!(out, Reload::Warm), "{out:?}\n{text}");
    assert_eq!(d.whole, None, "{text}");
}

#[test]
fn a_name_more_or_fewer_is_no_cold_check() {
    let mut d = start();
    let list = ("{ Button }", "{ Button, Switch }");
    let used = (
        "new Button(\"a\").show()",
        "new Button(\"a\").show() + new Switch().show()",
    );
    warm(&mut d, &with(&[list, used]));
    // Taken out again, with its use; then alone, and used by the save after.
    warm(&mut d, MAIN);
    warm(&mut d, &with(&[list]));
    warm(&mut d, &with(&[list, used]));
    // Under another name, over lines, as a type and as a constant, and of another module.
    let renamed = (
        "{ Button }",
        "{\n  Button,\n  Switch as Toggle,\n  type Size,\n  GAP,\n  wide,\n}",
    );
    let uses = (
        "return new Button(\"a\").show();",
        "const s: Size = { w: GAP };\n  return `${new Toggle().show()}${wide(s)}`;",
    );
    warm(&mut d, &with(&[renamed, uses]));
    let more = [
        ("{ other }", "{ more, other }"),
        ("other(),", "other(), more(),"),
    ];
    warm(&mut d, &with(&[renamed, uses, more[0], more[1]]));
    warm(&mut d, MAIN);
}

/// The same name of another module, in one save.
#[test]
fn a_name_moves_from_one_import_to_another() {
    let mut d = start();
    let of_ui = [
        ("{ Button }", "{ Button, GAP }"),
        ("return s.at", "return s.at + GAP"),
    ];
    warm(&mut d, &with(&of_ui));
    let of_other = [
        ("{ other }", "{ other, more as GAP }"),
        ("return s.at", "return s.at + GAP()"),
    ];
    warm(&mut d, &with(&of_other));
    warm(&mut d, &with(&of_ui));
}

/// The body that names it has the same text, and means another class.
#[test]
fn a_class_for_another_under_its_name() {
    let ui = "export class A { n(): number { return 1; } }\nexport class B { n(): number { return 2; } }\n";
    let main = "import { A as It } from \"./ui\";\nfunction n(): number { return new It().n(); }\n\
                function main() { console.log(n()); }\n";
    let mut d = Differential::start(&[("main.velt", main), ("ui.velt", ui)]).expect("it builds");
    warm(&mut d, &main.replace("A as It", "B as It"));
    warm(&mut d, main);
}

/// What only the cold check takes, and says as it does.
#[test]
fn an_import_that_changes_more_is_checked_cold() {
    let button = "{ Button }";
    let cases: &[(&[(&str, &str)], &str)] = &[
        (&[("\"./starts\"", "\"./starts.velt\"")], "changed"),
        // The module is evaluated for `main.velt` now, before its later imports.
        (
            &[("{ type Started }", "{ type Started, started }")],
            "for its types alone",
        ),
        (
            &[
                (button, "{ Button, Map }"),
                ("Map<string, number>()", "Map()"),
                ("m.set(\"a\", 1); ", ""),
            ],
            "hides a global",
        ),
        (&[(button, "{ Button, shapes }")], "the namespace `shapes`"),
        (&[(button, "{ Button, Swich }")], "an error"),
        (&[(button, "{ Button, Switch as other }")], "an error"),
        (
            &[
                ("{ type Started }", "{ }"),
                ("s: Started", "s: { at: number }"),
            ],
            "changed",
        ),
        (
            &[
                (button, "{ Button, type Size }"),
                ("counted(): number", "counted(s?: Size): number"),
            ],
            "changed",
        ),
        (&[(button, "{ Button, Started as Size }")], "an error"),
        (
            &[
                ("{ type Started }", "{ type Started as Begun }"),
                ("s: Started", "s: Begun"),
            ],
            "changed",
        ),
        (
            &[(
                "import { other }",
                "import { Switch } from \"./ui\";\nimport { other }",
            )],
            "outside the functions",
        ),
    ];
    for (edits, why) in cases {
        let out = start().reload(&[("main.velt", &with(edits))]);
        assert!(
            matches!(&out, Reload::Refused(r) if r.contains(why)),
            "{edits:?}: {out:?}, not `{why}`"
        );
    }
}

/// A constant that is the imported name under another one, and names a method: what the class has is decided
/// outside the bodies.
#[test]
fn a_constant_of_the_name_that_names_a_method_is_checked_cold() {
    let keys = "export const One: unique symbol = Symbol(\"one\");\nexport const Two: unique symbol = Symbol(\"two\");\n";
    let main = "import { One as Key, Two } from \"./keys\";\nconst KEY = Key;\n\
                class C { [KEY](): number { return 1; } }\n\
                function main() { const c: any = new C(); console.log(typeof c[Two], typeof c[Key]); }\n";
    let files = [("main.velt", main), ("keys.velt", keys)];
    let mut d = Differential::start(&files).expect("the program builds");
    let text = main.replace("{ One as Key, Two }", "{ Two as Key, Two }");
    let out = d.reload(&[("main.velt", &text)]);
    assert!(matches!(&out, Reload::Refused(_)), "{out:?}");
}

/// The program's own JSX runtime, which its tags call without naming it: an import of the runtime's that is
/// another function now under its name, and a component more in the file with the tags.
#[test]
fn an_import_of_the_programs_own_jsx_runtime() {
    let of_case = |file: &str| {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/reload/text_between_tags/1/"
        );
        std::fs::read_to_string(format!("{path}{file}")).expect("the case is there")
    };
    let marks = "export function plain(s: string): string { return s; }\nexport function loud(s: string): string { return s + \"!\"; }\n";
    let parts = "import { Element } from \"./jsx-runtime\";\nexport function One(p: { n: number }): Element { return new Element(`one ${p.n}`); }\n\
                 export function Two(p: { n: number }): Element { return new Element(`two ${p.n}`); }\n";
    let main = "// @jsxImportSource .\nimport { Element } from \"./jsx-runtime\";\nimport { One } from \"./parts\";\n\
                function page(): Element {\n  return <p>Hello <One n={1} /></p>;\n}\nfunction main() { console.log(page().html); }\n";
    let runtime = of_case("jsx-runtime.velt")
        .replacen(
            "export type Child",
            "import { plain as mark } from \"./marks\";\nexport type Child",
            1,
        )
        .replacen("${text(children)}</", "${mark(text(children))}</", 1);
    assert!(runtime.contains("{mark(text("), "the runtime calls it");
    let files = [
        ("main.velt", main),
        ("jsx-runtime.velt", &*runtime),
        ("marks.velt", marks),
        ("parts.velt", parts),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    let loud = runtime.replacen("plain as mark", "loud as mark", 1);
    let two =
        (main.replacen("{ One }", "{ One, Two }", 1)).replacen("</p>", "<Two n={2} /></p>", 1);
    for (file, text) in [
        ("jsx-runtime.velt", &*loud),
        ("main.velt", &*two),
        ("jsx-runtime.velt", &*runtime),
        ("main.velt", main),
    ] {
        let out = d.reload(&[(file, text)]);
        assert!(matches!(out, Reload::Warm), "{file}: {out:?}");
    }
}
