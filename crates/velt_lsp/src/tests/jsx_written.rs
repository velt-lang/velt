//! JSX that is written to an output (docs/internals/contracts/jsx.md "Writing to an output") in the
//! editor: the names in it are found as in an element, and no made up name is offered.

use super::client::{at, pos_of, uri, Client};
use super::jsx::{labels, RUNTIME};

const WRITES: &str = "
export class Out { n: number = 0; }
export function jsxWriteMarkup(out: Out, markup: string): void { out.n += 1; }
export function jsxWriteText(out: Out, text: string): void { out.n += 1; }
export function jsxWriteAttr(out: Out, name: string, value: AttrValue): void { out.n += 1; }
export function jsxWriteChild(out: Out, child: Child): void { out.n += 1; }
export function jsxWritten(write: (out: Out) => void): Element { return new Element(\"\"); }
";

const PAGE: &str = r#"// @jsxImportSource ./jsx_ui
import { Out } from "./jsx_ui/jsx-runtime";
function Card(props: { title: string }): JSX.Element {
  return <div class="card">{props.title}</div>;
}
const draw: (names: string[], out: Out) => void = (names) => {
  const label = "x";
  return <div id={label}>{names.map((name) => <Card title={name} />)}</div>;
};
"#;

#[test]
fn names_in_written_jsx_are_found() {
    let mut client = Client::start_with_std();
    let lists = RUNTIME.replace("Child = Element |", "Child = Element | Element[] |");
    let runtime = format!("{lists}{WRITES}");
    client.open(&uri("jsx_ui/jsx-runtime.velt"), &runtime);
    let doc = uri("jsx_written.velt");
    client.open(&doc, PAGE);
    let said = client.diagnostics(&doc);
    assert_eq!(
        said["diagnostics"].as_array().map(Vec::len),
        Some(0),
        "{said}"
    );
    for (used, delta, declared) in [
        ("{label}", 1, "label ="),
        ("title={name}", 7, "name) =>"),
        ("<Card title", 1, "Card(props"),
        ("title={name}", 0, "title: string"),
    ] {
        let (line, col) = pos_of(PAGE, used, delta);
        let loc = client.request("textDocument/definition", at(&doc, line, col));
        let start = &loc["range"]["start"];
        let (line, col) = pos_of(PAGE, declared, 0);
        assert_eq!(start["line"], line, "{used}: {loc}");
        assert_eq!(start["character"], col, "{used}: {loc}");
    }
    let (line, col) = pos_of(PAGE, "{label}", 1);
    let offered = labels(&client.request("textDocument/completion", at(&doc, line, col)));
    assert!(offered.contains(&"names".to_string()), "{offered:?}");
    assert!(!offered.iter().any(|l| l.starts_with('(')), "{offered:?}");
    client.shutdown();
}
