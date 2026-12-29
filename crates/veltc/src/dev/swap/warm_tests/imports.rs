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
