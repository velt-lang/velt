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
    start_with(MAIN, APP)
}

fn start_with(main: &str, app: &str) -> Differential {
    let of = |name: &str| golden(&format!("_jsx_write/{name}"));
    let (core, runtime, index) = (of("core"), of("out/jsx-runtime"), of("out/index"));
    let files = [
        ("main.velt", main),
        ("app.velt", app),
        ("_jsx_write/core.velt", &core),
        ("_jsx_write/out/jsx-runtime.velt", &runtime),
        ("_jsx_write/out/index.velt", &index),
    ];
    Differential::start(&files).expect("the program builds")
}

/// A text, an attribute, an element more and one less, a condition, a list's row: each is taken
/// from the kept check, in both definitions of a tag. One of what the source spells out alone, a text or
/// an element with nothing to evaluate, is a literal edit.
#[test]
fn edits_of_written_jsx_reload_warm() {
    let mut d = start();
    let mut now = APP.to_string();
    for (from, to, literal) in [
        (">Row: ", ">The row: ", true),
        ("<b>Names</b>", "<b>All of the names</b>", true),
        ("id=\"row\"", "id=\"one\"", true),
        ("class={name}", "class={name} n={n}", false),
        ("{name}</li>", "{name}<i>new</i></li>", true),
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

/// The same of an element between a component's tags, whose function is made where it stands.
#[test]
fn edits_of_an_element_that_is_a_value_reload_warm() {
    let mut now = APP.replace(
        "export function Plain",
        "function Box(props: { children: Child }) {
  return <div>{props.children}</div>;
}
export const Held = made((props: { n: number }) => {
  return <Box><p title=\"t\">Held: {props.n}</p></Box>;
});
export function Plain",
    );
    now = now.replace(
        "import { made }",
        "import type { Child } from \"./_jsx_write/core\";\nimport { made }",
    );
    let main = MAIN.replace("<Plain n={1} />", "<Plain n={1} /><Held n={2} />");
    let main = main.replace("import { List", "import { Held, List");
    let mut d = start_with(&main, &now);
    for (from, to, literal) in [
        ("Held: ", "It holds: ", true),
        ("title=\"t\"", "title={`t${props.n}`}", false),
        ("{props.n}</p>", "{props.n}<b>{props.n + 1}</b></p>", false),
        ("<b>{props.n + 1}</b></p>", "</p>", false),
        ("{props.n}</p>", "{props.n > 1 && <i>many</i>}</p>", false),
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

const RAW: &str = "/** @jsxImportSource ./_jsx_write/raw */
import { Out } from \"./_jsx_write/core\";
function draw(f: (out: Out) => void): string {
  const out = new Out();
  f(out);
  return out.parts.join(\"|\");
}
export function page(code: string, n: number): string {
  return draw(() => <p>Page<script type=\"module\">run: {code}</script><b>end</b></p>);
}
";

/// Inside a tag whose children are no markup (`jsxWriteRaw`): its text, its opening tag, which every
/// call of the function is given, a child more, another and one less are each taken from the kept check.
#[test]
fn edits_inside_a_tag_whose_children_are_no_markup_reload_warm() {
    let main = "import { page } from \"./page\";
function main() { console.log(page(\"a < b\", 2)); }
";
    let (core, runtime) = (
        golden("_jsx_write/core"),
        golden("_jsx_write/raw/jsx-runtime"),
    );
    let mut d = Differential::start(&[
        ("main.velt", main),
        ("page.velt", RAW),
        ("_jsx_write/core.velt", &core),
        ("_jsx_write/raw/jsx-runtime.velt", &runtime),
    ])
    .expect("the program builds");
    let mut now = RAW.to_string();
    for (from, to) in [
        ("run: ", "it runs: "),
        ("type=\"module\"", "type=\"text/plain\" id=\"s\""),
        ("{code}</script>", "{code}{n}</script>"),
        ("{code}{n}", "{n > 1 ? code : n}"),
        ("type=\"text/plain\"", "type={code}"),
        ("it runs: {n > 1 ? code : n}", ""),
        (
            "<script type={code} id=\"s\"></script>",
            "<pre>{code}</pre>",
        ),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("page.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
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

/// Functions more in a file with written JSX: one used as a tag has its second definition too, one that isn't or
/// that gives no JSX has none. Each used, edited, unused, gone and there again.
#[test]
fn a_component_more_is_written_as_any() {
    let list = "export const List";
    for (more, tag) in [
        (
            "function Cell(props: { n: number }) {\n  const m = props.n + 1;\n  return <li class=\"cell\">{m}</li>;\n}",
            "<Cell n={i} />",
        ),
        (
            "function Kept(props: { n: number }) {\n  const m = props.n + 1;\n  const li = <li>{m}</li>;\n  return li;\n}",
            "<Kept n={i} />",
        ),
        ("function plus(n: number) { return n + 1; }", "<i>{plus(i)}</i>"),
        ("function cell(n: number) { return <i>{n + 1}</i>; }", "{cell(i)}"),
        ("const Made = made((props: { n: number }) => <i>{props.n + 1}</i>);", "<Made n={i} />"),
    ] {
        let mut d = start();
        let alone = APP.replacen(list, &format!("{more}\n{list}"), 1);
        let used = alone.replacen("n={i} />)}", &format!("n={{i}} />)}}{{props.names.map((n, i) => <b>{tag}</b>)}}"), 1);
        let edited = used.replacen("n + 1", "n + 2", 1);
        assert!(alone != APP && used != alone && edited != used);
        for (what, text) in [("used", &used), ("edited", &edited), ("used", &used), ("alone", &alone), ("gone", &APP.to_string()), ("again", &edited)] {
            let out = d.reload(&[("app.velt", text)]);
            assert!(matches!(out, Reload::Warm), "{more} {what}: {out:?}");
        }
    }
}
