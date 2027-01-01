//! Edits of JSX that is written to an output (velt_sema `body/expr/jsx/write.rs`): of a function
//! made by a call and of one used as a tag, which has two definitions of the same code
//! (`collect/jsx_written.rs`). `Differential` compares each version with a cold build.

use super::differential::{refused, Differential, Reload};
use super::golden;

const APP: &str = "/** @jsxImportSource ./_jsx_write/out */
import { made } from \"./_jsx_write/out/index\";
export function Row(props: { name: string; n: number }) {
  const { name, n } = props;
  return <li id=\"row\" class={name}>Row: {name}</li>;
}
export const List = made((props: { names: string[] }) => {
  return <ul><b>Names</b>{props.names.map((n, i) => <Row name={n} n={i} />)}</ul>;
});
export function Plain(props: { n: number }) {
  const n = props.n;
  return n;
}
";

const MAIN: &str = "/** @jsxImportSource ./_jsx_write/out */
import { view } from \"./_jsx_write/out/index\";
import { List, Plain, Row } from \"./app\";
function main() {
  console.log(view(() => <div><List names={[\"a\", \"b\"]} /><Plain n={1} /></div>));
  console.log((<Row name=\"value\" n={5} />).text());
}
";

fn start() -> Differential {
    let of = |name: &str| golden(&format!("_jsx_write/{name}"));
    let (core, runtime, index) = (of("core"), of("out/jsx-runtime"), of("out/index"));
    let files = [
        ("main.velt", MAIN),
        ("app.velt", APP),
        ("_jsx_write/core.velt", &core),
        ("_jsx_write/out/jsx-runtime.velt", &runtime),
        ("_jsx_write/out/index.velt", &index),
    ];
    Differential::start(&files).expect("the program builds")
}

/// A text, an attribute, an element more and one less, a condition, a list's row: each is taken
/// from the kept check, in both definitions of a tag. A text alone is a literal edit.
#[test]
fn edits_of_written_jsx_reload_warm() {
    let mut d = start();
    let mut now = APP.to_string();
    for (from, to, literal) in [
        (">Row: ", ">The row: ", true),
        ("<b>Names</b>", "<b>All of the names</b>", true),
        ("id=\"row\"", "id=\"one\"", false),
        ("class={name}", "class={name} n={n}", false),
        ("{name}</li>", "{name}<i>new</i></li>", false),
        ("<i>new</i></li>", "{n > 0 && <i>new</i>}</li>", false),
        (
            "{n > 0 && <i>new</i>}",
            "{n > 1 ? <i>new</i> : \"old\"}",
            false,
        ),
        ("{n > 1 ? <i>new</i> : \"old\"}</li>", "</li>", false),
        ("<Row name={n} n={i} />", "<p>{i}</p>", false),
        ("<p>{i}</p>", "<Row name={n} n={i} />", false),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let before = d.literals;
        let out = d.reload(&[("app.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        let why = d.kept.as_ref().and_then(|k| k.more_than_literals());
        assert_eq!(d.literals > before, literal, "{to}: {why:?}");
    }
}

const BUILT: &str = "/** @jsxImportSource ./_jsx_write/builder */
import { Out } from \"./_jsx_write/builder/jsx-runtime\";
function draw(f: (out: Out) => void): string {
  const out = new Out();
  f(out);
  out.add(\"\");
  return out.pieces.join(\"|\");
}
export function page(n: number): string {
  return draw(() => <p class=\"c\">Number: {n}<b>end</b></p>);
}
";

/// A runtime with `jsxMarkupBuilder` is asked for it by a build alone: here its `jsxWriteMarkup` is
/// called, and a text alone is a literal edit.
#[test]
fn a_text_of_a_runtime_with_a_builder_is_a_literal_edit() {
    let main = "import { page } from \"./page\";
function main() { console.log(page(1)); }
";
    let (core, runtime) = (
        golden("_jsx_write/core"),
        golden("_jsx_write/builder/jsx-runtime"),
    );
    let mut d = Differential::start(&[
        ("main.velt", main),
        ("page.velt", BUILT),
        ("_jsx_write/core.velt", &core),
        ("_jsx_write/builder/jsx-runtime.velt", &runtime),
    ])
    .expect("the program builds");
    let mut now = BUILT.to_string();
    for (from, to) in [
        ("Number: ", "The number: "),
        ("<b>end</b>", "<b>the end</b>"),
    ] {
        now = now.replacen(from, to, 1);
        let before = d.literals;
        let out = d.reload(&[("page.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        let why = d.kept.as_ref().and_then(|k| k.more_than_literals());
        assert!(d.literals > before, "{to}: {why:?}");
    }
}

/// A function whose JSX could not be written gets a second definition, or loses it: a cold build.
#[test]
fn an_edit_that_gives_or_takes_a_written_definition_refuses() {
    let given = APP.replace("  return n;", "  return <i>{n}</i>;");
    let taken = APP.replace(
        "return <li id=\"row\" class={name}>Row: {name}</li>;",
        "const li = <li>{name}</li>;\n  return li;",
    );
    for edited in [given, taken] {
        refused(
            &[start().reload(&[("app.velt", &edited)])],
            "can be written",
        );
    }
}
